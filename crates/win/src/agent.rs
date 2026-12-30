//! Lo que sigue vivo con la ventana cerrada: icono de la bandeja, atajo global y captura.
//! Trabaja en su propio hilo para no interferir con los mensajes de GPUI.

use crate::lang::t;
use crate::tr;
use std::cell::{Cell, OnceCell};
use std::os::windows::ffi::{OsStrExt, OsStringExt};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicIsize, Ordering};
use std::sync::{Mutex, PoisonError, mpsc};
use std::time::Duration;

use anyhow::{Context, Result, anyhow};
use image::RgbaImage;
use windows::Win32::Foundation::{
    ERROR_ALREADY_EXISTS, GetLastError, HWND, LPARAM, LRESULT, POINT, WPARAM,
};
use windows::Win32::Graphics::Dwm::DwmFlush;
use windows::Win32::System::DataExchange::COPYDATASTRUCT;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Threading::CreateMutexW;
use windows::Win32::UI::HiDpi::{
    DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, SetThreadDpiAwarenessContext,
};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    HOT_KEY_MODIFIERS, MOD_ALT, MOD_CONTROL, MOD_NOREPEAT, MOD_SHIFT, MOD_WIN, RegisterHotKey,
    UnregisterHotKey,
};
use windows::Win32::UI::Shell::{
    NIF_ICON, NIF_INFO, NIF_MESSAGE, NIF_TIP, NIIF_NOSOUND, NIIF_USER, NIM_ADD, NIM_DELETE,
    NIM_MODIFY, NOTIFYICONDATAW, Shell_NotifyIconW,
};
use windows::Win32::UI::WindowsAndMessaging::*;
use windows_core::{HSTRING, PCWSTR, w};

use crate::capture::Selection;
pub use crate::capture::{Aids, Kind};
use crate::hotkey::Hotkey;
use crate::record;
pub use crate::record::Recording;
use crate::scroll::{self, End};
use crate::{capture, window};

pub enum Event {
    /// Mostrar el editor, quizá con un archivo.
    Open(Option<PathBuf>),
    Captured(RgbaImage),
    Recorded(Recording),
    Preferences,
    /// Se cambiaron la lupa o los ejes durante la captura.
    Aids(Aids),
    Quit,
    Failed(String),
}

const TRAY: u32 = WM_APP + 1;
const CAPTURE: u32 = WM_APP + 2;
const SET_HOTKEY: u32 = WM_APP + 3;
const NOTIFY: u32 = WM_APP + 4;
const STOP: u32 = WM_APP + 5;
const SHOW_ICON: u32 = WM_APP + 6;

/// Lo que puede tener su propio atajo.
const KINDS: [Kind; 3] = [Kind::Image, Kind::Scroll, Kind::Video];

/// Sin icono no hay avisos: se pone este rato, en milisegundos, y se vuelve a quitar.
const NOTICE_TIMER: usize = 1;
const NOTICE_TIME: u32 = 15_000;

/// Lo que tarda en desvanecerse el menú de la bandeja, para que no salga en la captura.
const MENU_FADE: Duration = Duration::from_millis(250);

/// Ventana que se aparta mientras se captura.
static EDITOR: AtomicIsize = AtomicIsize::new(0);

pub fn set_editor(hwnd: isize) {
    EDITOR.store(hwnd, Ordering::Relaxed);
}

static AIDS: Mutex<Option<Aids>> = Mutex::new(None);

/// Lupa y ejes para la próxima captura.
pub fn set_aids(aids: Aids) {
    *AIDS.lock().unwrap_or_else(PoisonError::into_inner) = Some(aids);
}

fn aids() -> Aids {
    AIDS.lock()
        .unwrap_or_else(PoisonError::into_inner)
        .unwrap_or_default()
}

struct State {
    name: &'static str,
    send: Box<dyn Fn(Event)>,
    /// El de cada `Kind`.
    hotkeys: [Cell<Option<Hotkey>>; KINDS.len()],
    capturing: Cell<bool>,
    /// Si el usuario quiere el icono a la vista.
    icon: Cell<bool>,
    /// Explorer lo avisa al reiniciarse: hay que volver a poner el icono.
    taskbar_created: u32,
}

thread_local! {
    static STATE: OnceCell<State> = const { OnceCell::new() };
}

/// Control desde el resto del programa. Sus llamadas esperan al otro hilo:
/// usarlas en segundo plano, nunca desde el hilo de GPUI.
#[derive(Clone, Copy)]
pub struct Agent(isize);

impl Agent {
    fn send(self, message: u32, wparam: usize, lparam: isize) -> isize {
        let window = HWND(self.0 as _);
        unsafe { SendMessageW(window, message, Some(WPARAM(wparam)), Some(LPARAM(lparam))).0 }
    }

    /// `false` si otra app ya usa ese atajo; en tal caso se queda el anterior.
    pub fn set_hotkey(self, kind: Kind, hotkey: Option<Hotkey>) -> bool {
        let pointer = hotkey.as_ref().map_or(std::ptr::null(), |h| h as *const _);
        self.send(SET_HOTKEY, kind as usize, pointer as isize) != 0
    }

    /// Pone o quita el icono. Empieza quitado, para que no parpadee si no se quiere.
    pub fn show_icon(self, show: bool) {
        self.send(SHOW_ICON, show.into(), 0);
    }

    pub fn notify(self, title: &str, text: &str) {
        let text = (HSTRING::from(title), HSTRING::from(text));
        self.send(NOTIFY, 0, &raw const text as isize);
    }

    /// Quita el icono y termina el hilo.
    pub fn stop(self) {
        self.send(STOP, 0, 0);
    }

    /// No espera: el resultado llega como `Event`.
    pub fn capture(self, kind: Kind) {
        let window = Some(HWND(self.0 as _));
        unsafe {
            let _ = PostMessageW(window, CAPTURE, WPARAM(kind as usize), LPARAM(0));
        }
    }
}

/// Arranca el hilo. `None` si el programa ya estaba abierto: se le pasa `open` y hay que salir.
/// `open` es `None` cuando no hace falta mostrar nada.
pub fn start(
    name: &'static str,
    open: Option<Option<&Path>>,
    send: impl Fn(Event) + Send + 'static,
) -> Result<Option<Agent>> {
    let class = HSTRING::from(format!("{name}-bandeja"));
    unsafe {
        // Se libera solo al terminar el proceso.
        CreateMutexW(
            None,
            false,
            &HSTRING::from(format!("Local\\{name}-abierto")),
        )?;
        if GetLastError() == ERROR_ALREADY_EXISTS {
            if let Some(file) = open {
                hand_over(&class, file)?;
            }
            return Ok(None);
        }
    }
    let (ready, started) = mpsc::channel();
    std::thread::Builder::new()
        .name("bandeja".into())
        .spawn(move || match create(name, &class, Box::new(send)) {
            Ok(window) => {
                let _ = ready.send(Ok(Agent(window.0 as isize)));
                let mut message = MSG::default();
                unsafe {
                    while GetMessageW(&mut message, None, 0, 0).as_bool() {
                        let _ = TranslateMessage(&message);
                        DispatchMessageW(&message);
                    }
                }
            }
            Err(e) => {
                let _ = ready.send(Err(e));
            }
        })?;
    started
        .recv()
        .context(t("la bandeja no arrancó", "the tray icon didn't start"))?
        .map(Some)
}

/// Pide al programa que ya está abierto que se muestre.
fn hand_over(class: &HSTRING, file: Option<&Path>) -> Result<()> {
    // Puede estar arrancando todavía.
    let window = (0..40)
        .find_map(|_| {
            let found = unsafe { FindWindowW(class, None) };
            if found.is_err() {
                std::thread::sleep(Duration::from_millis(50));
            }
            found.ok()
        })
        .ok_or_else(|| {
            anyhow!(t(
                "el programa ya está abierto, pero no responde",
                "the app is already open but not responding"
            ))
        })?;
    let path: Vec<u16> = match file {
        Some(file) => std::path::absolute(file)?
            .as_os_str()
            .encode_wide()
            .collect(),
        None => Vec::new(),
    };
    let data = COPYDATASTRUCT {
        dwData: 1,
        cbData: size_of_val(path.as_slice()) as u32,
        lpData: path.as_ptr() as *mut _,
    };
    unsafe {
        let mut process = 0;
        GetWindowThreadProcessId(window, Some(&mut process));
        let _ = AllowSetForegroundWindow(process);
        SendMessageW(
            window,
            WM_COPYDATA,
            None,
            Some(LPARAM(&raw const data as isize)),
        );
    }
    Ok(())
}

fn create(name: &'static str, class: &HSTRING, send: Box<dyn Fn(Event)>) -> Result<HWND> {
    unsafe {
        SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        let taskbar_created = RegisterWindowMessageW(w!("TaskbarCreated"));
        STATE.with(|state| {
            let _ = state.set(State {
                name,
                send,
                hotkeys: Default::default(),
                capturing: Cell::new(false),
                icon: Cell::new(false),
                taskbar_created,
            });
        });
        let instance = GetModuleHandleW(None)?.into();
        RegisterClassW(&WNDCLASSW {
            lpfnWndProc: Some(window_proc),
            hInstance: instance,
            lpszClassName: PCWSTR(class.as_ptr()),
            ..Default::default()
        });
        // Invisible, pero no «solo de mensajes»: esas no reciben el aviso de Explorer.
        let window = CreateWindowExW(
            WS_EX_TOOLWINDOW,
            class,
            None,
            WS_POPUP,
            0,
            0,
            0,
            0,
            None,
            None,
            Some(instance),
            None,
        )?;
        Ok(window)
    }
}

fn icon_data(window: HWND) -> NOTIFYICONDATAW {
    NOTIFYICONDATAW {
        cbSize: size_of::<NOTIFYICONDATAW>() as u32,
        hWnd: window,
        uID: 1,
        ..Default::default()
    }
}

fn write_text(to: &mut [u16], text: &[u16]) {
    let length = text.len().min(to.len() - 1);
    to[..length].copy_from_slice(&text[..length]);
    to[length] = 0;
}

fn add_icon(window: HWND, name: &str) {
    let mut data = icon_data(window);
    data.uFlags = NIF_MESSAGE | NIF_ICON | NIF_TIP;
    data.uCallbackMessage = TRAY;
    write_text(&mut data.szTip, &HSTRING::from(name));
    unsafe {
        let side = GetSystemMetrics(SM_CXSMICON);
        // El icono número 1 del ejecutable. Compartido: no hay que liberarlo.
        let icon = GetModuleHandleW(None).ok().and_then(|module| {
            let id = PCWSTR(1 as _);
            LoadImageW(Some(module.into()), id, IMAGE_ICON, side, side, LR_SHARED).ok()
        });
        data.hIcon = match icon {
            Some(icon) => HICON(icon.0),
            None => LoadIconW(None, IDI_APPLICATION).unwrap_or_default(),
        };
        let _ = Shell_NotifyIconW(NIM_ADD, &data);
    }
}

fn remove_icon(window: HWND) {
    unsafe {
        let _ = Shell_NotifyIconW(NIM_DELETE, &icon_data(window));
    }
}

/// El número con el que Windows avisa de un atajo.
fn hotkey_id(kind: Kind) -> i32 {
    kind as i32 + 1
}

fn register(window: HWND, kind: Kind, hotkey: Hotkey) -> bool {
    let mut modifiers: HOT_KEY_MODIFIERS = MOD_NOREPEAT;
    for (on, modifier) in [
        (hotkey.ctrl, MOD_CONTROL),
        (hotkey.alt, MOD_ALT),
        (hotkey.shift, MOD_SHIFT),
        (hotkey.win, MOD_WIN),
    ] {
        if on {
            modifiers |= modifier;
        }
    }
    unsafe { RegisterHotKey(Some(window), hotkey_id(kind), modifiers, hotkey.key.into()).is_ok() }
}

fn change_hotkey(window: HWND, state: &State, kind: Kind, new: Option<Hotkey>) -> bool {
    let current = &state.hotkeys[kind as usize];
    let old = current.get();
    if old.is_some() {
        unsafe {
            let _ = UnregisterHotKey(Some(window), hotkey_id(kind));
        }
    }
    let accepted = new.is_none_or(|new| register(window, kind, new));
    if accepted {
        current.set(new);
    } else if old.is_some_and(|old| !register(window, kind, old)) {
        current.set(None);
    }
    accepted
}

fn capture(state: &State, kind: Kind) {
    if state.capturing.replace(true) {
        return;
    }
    let editor = EDITOR.load(Ordering::Relaxed);
    let before = unsafe { GetForegroundWindow() };
    window::cloak(editor, true);
    unsafe {
        // Dos cuadros: que la pantalla ya se haya dibujado sin el editor.
        let _ = DwmFlush();
        let _ = DwmFlush();
    }
    let old = aids();
    let mut new = old;
    let result = capture::select_region(&mut new, kind);
    if new != old {
        set_aids(new);
        (state.send)(Event::Aids(new));
    }
    // Lo último que hay que decir, si la captura no salió del todo.
    let mut notice = None;
    let result = result.and_then(|selection| {
        Ok(match selection {
            None => None,
            Some(Selection::Image(image)) => Some(Event::Captured(image)),
            Some(Selection::Video(area)) => {
                // Cualquiera de los atajos la termina: se enseña el de grabar, si tiene.
                let mut hotkeys = [Kind::Video, Kind::Image, Kind::Scroll]
                    .into_iter()
                    .filter_map(|kind| state.hotkeys[kind as usize].get());
                let shortcut = hotkeys.next().map(|h| h.label());
                let recording = record::record(area, shortcut)?;
                if recording.hit_limit {
                    notice = Some(t(
                        "La grabación llegó al máximo de 10 minutos",
                        "The recording reached the 10-minute limit",
                    ));
                }
                Some(Event::Recorded(recording))
            }
            Some(Selection::Scroll(area)) => {
                let (image, end) = scroll::capture(area)?;
                notice = match end {
                    End::Done => None,
                    End::Unmoved => Some(t(
                        "Esa zona no se desplaza con la rueda",
                        "That area doesn't scroll with the wheel",
                    )),
                    End::Lost => Some(t(
                        "Se capturó hasta donde se pudo unir",
                        "Captured as far as it could be joined",
                    )),
                };
                Some(Event::Captured(image))
            }
        })
    });
    if !matches!(result, Ok(Some(_))) {
        window::cloak(editor, false);
        unsafe {
            let _ = SetForegroundWindow(before);
        }
    }
    match result {
        // El editor se descubre al mostrarse, ya con la imagen nueva.
        Ok(Some(event)) => {
            (state.send)(event);
            if let Some(notice) = notice {
                (state.send)(Event::Failed(notice.into()));
            }
        }
        Ok(None) => {}
        Err(e) => (state.send)(Event::Failed(tr!(
            "No se pudo capturar: {e:#}",
            "Couldn't capture: {e:#}"
        ))),
    }
    state.capturing.set(false);
}

fn show_menu(window: HWND, state: &State) -> Result<()> {
    if state.capturing.get() {
        return Ok(());
    }
    let label = |kind: Kind, name: &str| {
        HSTRING::from(match state.hotkeys[kind as usize].get() {
            Some(hotkey) => format!("{name}\t{}", hotkey.label()),
            None => name.into(),
        })
    };
    let chosen = unsafe {
        let menu = CreatePopupMenu()?;
        let image = label(Kind::Image, t("Capturar pantalla", "Capture screen"));
        AppendMenuW(menu, MF_STRING, 1, &image)?;
        let scroll = t("Capturar con desplazamiento", "Scrolling capture");
        AppendMenuW(menu, MF_STRING, 5, &label(Kind::Scroll, scroll))?;
        if crate::video::available() {
            let video = label(Kind::Video, t("Grabar video", "Record video"));
            AppendMenuW(menu, MF_STRING, 6, &video)?;
        }
        AppendMenuW(
            menu,
            MF_STRING,
            2,
            &HSTRING::from(t("Abrir editor", "Open editor")),
        )?;
        AppendMenuW(
            menu,
            MF_STRING,
            3,
            &HSTRING::from(t("Preferencias", "Preferences")),
        )?;
        AppendMenuW(menu, MF_SEPARATOR, 0, None)?;
        AppendMenuW(menu, MF_STRING, 4, &HSTRING::from(t("Salir", "Quit")))?;
        SetMenuDefaultItem(menu, 2, 0)?;
        let mut at = POINT::default();
        GetCursorPos(&mut at)?;
        // Sin esto el menú no se cierra al hacer clic fuera.
        let _ = SetForegroundWindow(window);
        let flags = TPM_RETURNCMD | TPM_NONOTIFY | TPM_RIGHTBUTTON;
        let chosen = TrackPopupMenu(menu, flags, at.x, at.y, None, window, None);
        let _ = DestroyMenu(menu);
        chosen.0
    };
    match chosen {
        1 | 5 | 6 => {
            std::thread::sleep(MENU_FADE);
            let kind = match chosen {
                5 => Kind::Scroll,
                6 => Kind::Video,
                _ => Kind::Image,
            };
            capture(state, kind);
        }
        2 => (state.send)(Event::Open(None)),
        3 => (state.send)(Event::Preferences),
        4 => (state.send)(Event::Quit),
        _ => {}
    }
    Ok(())
}

fn handle(
    window: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
    state: &State,
) -> Option<LRESULT> {
    match message {
        TRAY => match lparam.0 as u32 & 0xFFFF {
            // Grabando, un clic en el icono es la forma más rápida de terminar.
            WM_LBUTTONUP | WM_RBUTTONUP if record::stop() => {}
            WM_LBUTTONUP => (state.send)(Event::Open(None)),
            WM_RBUTTONUP => {
                let _ = show_menu(window, state);
            }
            _ => {}
        },
        // El mismo atajo termina la grabación.
        WM_HOTKEY if record::stop() => {}
        WM_HOTKEY => {
            let kind = KINDS
                .into_iter()
                .find(|kind| hotkey_id(*kind) as usize == wparam.0);
            capture(state, kind?);
        }
        CAPTURE => {
            let kind = KINDS.into_iter().find(|kind| *kind as usize == wparam.0);
            capture(state, kind.unwrap_or_default());
        }
        SET_HOTKEY => {
            // Lo envía `Agent::set_hotkey`, que espera la respuesta: el puntero sigue vivo.
            let hotkey = unsafe { (lparam.0 as *const Hotkey).as_ref() }.copied();
            let kind = *KINDS.get(wparam.0)?;
            return Some(LRESULT(change_hotkey(window, state, kind, hotkey) as isize));
        }
        NOTIFY => {
            let Some((title, text)) = (unsafe { (lparam.0 as *const (HSTRING, HSTRING)).as_ref() })
            else {
                return Some(LRESULT(0));
            };
            if !state.icon.get() {
                add_icon(window, state.name);
                unsafe { SetTimer(Some(window), NOTICE_TIMER, NOTICE_TIME, None) };
            }
            let mut data = icon_data(window);
            data.uFlags = NIF_INFO;
            data.dwInfoFlags = NIIF_USER | NIIF_NOSOUND;
            write_text(&mut data.szInfoTitle, title);
            write_text(&mut data.szInfo, text);
            unsafe {
                let _ = Shell_NotifyIconW(NIM_MODIFY, &data);
            }
        }
        WM_COPYDATA => {
            let data = unsafe { (lparam.0 as *const COPYDATASTRUCT).as_ref() }?;
            let file =
                (data.dwData == 1 && data.cbData >= 2 && !data.lpData.is_null()).then(|| {
                    let length = data.cbData as usize / 2;
                    let text = unsafe { std::slice::from_raw_parts(data.lpData.cast(), length) };
                    PathBuf::from(std::ffi::OsString::from_wide(text))
                });
            (state.send)(Event::Open(file));
            return Some(LRESULT(1));
        }
        SHOW_ICON => {
            let show = wparam.0 != 0;
            // Si no cambia, no tocarlo: puede estar puesto por un aviso.
            if state.icon.replace(show) != show {
                if show {
                    add_icon(window, state.name);
                } else {
                    remove_icon(window);
                }
            }
        }
        WM_TIMER if wparam.0 == NOTICE_TIMER => {
            unsafe {
                let _ = KillTimer(Some(window), NOTICE_TIMER);
            }
            if !state.icon.get() {
                remove_icon(window);
            }
        }
        STOP => unsafe {
            remove_icon(window);
            for kind in KINDS {
                change_hotkey(window, state, kind, None);
            }
            PostQuitMessage(0);
        },
        _ if message == state.taskbar_created => {
            if state.icon.get() {
                add_icon(window, state.name);
            }
        }
        _ => return None,
    }
    Some(LRESULT(0))
}

unsafe extern "system" fn window_proc(
    window: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    STATE
        .with(|state| handle(window, message, wparam, lparam, state.get()?))
        .unwrap_or_else(|| unsafe { DefWindowProcW(window, message, wparam, lparam) })
}
