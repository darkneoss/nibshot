//! Crea archivos MP4 (H.264, sin sonido) con lo que trae Windows.
//!
//! Las funciones se buscan al usarlas: los Windows N no las traen, y si el programa
//! dependiera de ellas no llegaría ni a abrirse.

use std::path::Path;
use std::sync::OnceLock;
use std::sync::mpsc::{SyncSender, TrySendError, sync_channel};
use std::thread::JoinHandle;

use anyhow::{Context, Result, anyhow};
use windows::Win32::Media::MediaFoundation::*;
use windows::Win32::System::Com::{COINIT_MULTITHREADED, CoInitializeEx, CoUninitialize};
use windows::Win32::System::LibraryLoader::{
    GetProcAddress, LOAD_LIBRARY_SEARCH_SYSTEM32, LoadLibraryExW,
};
use windows_core::{HRESULT, HSTRING, Interface, PCSTR, PCWSTR, s, w};

use crate::lang::t;

/// Un segundo, en las unidades de tiempo de Windows.
pub(crate) const SECOND: i64 = 10_000_000;
pub(crate) const FRAMES: i64 = 30;

/// Lo máximo que admite el codificador de Windows.
const MAX_SIDE: u32 = 4096;
const MAX_AREA: u32 = 4096 * 2304;

/// Cuadros que pueden esperar a que se codifiquen los anteriores.
const QUEUE: usize = 4;

type Raw = *mut core::ffi::c_void;

struct Functions {
    startup: unsafe extern "system" fn(u32, u32) -> HRESULT,
    shutdown: unsafe extern "system" fn() -> HRESULT,
    media_type: unsafe extern "system" fn(*mut Raw) -> HRESULT,
    sample: unsafe extern "system" fn(*mut Raw) -> HRESULT,
    buffer: unsafe extern "system" fn(u32, *mut Raw) -> HRESULT,
    writer: unsafe extern "system" fn(PCWSTR, Raw, Raw, *mut Raw) -> HRESULT,
}

// Los tipos ya están en `Functions`.
#[allow(clippy::missing_transmute_annotations)]
fn functions() -> Option<&'static Functions> {
    static FUNCTIONS: OnceLock<Option<Functions>> = OnceLock::new();
    FUNCTIONS
        .get_or_init(|| unsafe {
            let load = |name| LoadLibraryExW(name, None, LOAD_LIBRARY_SEARCH_SYSTEM32).ok();
            let platform = load(w!("mfplat.dll"))?;
            let reader = load(w!("mfreadwrite.dll"))?;
            let find = |module, name: PCSTR| GetProcAddress(module, name);
            // Las firmas son las de la documentación de Windows.
            Some(Functions {
                startup: std::mem::transmute(find(platform, s!("MFStartup"))?),
                shutdown: std::mem::transmute(find(platform, s!("MFShutdown"))?),
                media_type: std::mem::transmute(find(platform, s!("MFCreateMediaType"))?),
                sample: std::mem::transmute(find(platform, s!("MFCreateSample"))?),
                buffer: std::mem::transmute(find(platform, s!("MFCreateMemoryBuffer"))?),
                writer: std::mem::transmute(find(reader, s!("MFCreateSinkWriterFromURL"))?),
            })
        })
        .as_ref()
}

/// Si este Windows puede crear videos.
pub fn available() -> bool {
    functions().is_some()
}

/// Tamaño del video para una zona: lados pares y dentro de lo que admite Windows.
pub(crate) fn video_size(width: u32, height: u32) -> (u32, u32) {
    let (w, h) = (width as f64, height as f64);
    let scale = (MAX_SIDE as f64 / w.max(h))
        .min((MAX_AREA as f64 / (w * h)).sqrt())
        .min(1.0);
    let even = |v: f64| ((v * scale) as u32 & !1).max(2);
    (even(w), even(h))
}

pub(crate) struct Frame {
    /// BGRA, la fila de arriba primero.
    pub pixels: Vec<u8>,
    /// Momento y duración, en unidades de `SECOND`.
    pub at: i64,
    pub length: i64,
}

/// Codifica en su propio hilo para no frenar la captura.
pub(crate) struct Encoder {
    frames: SyncSender<Frame>,
    thread: JoinHandle<Result<()>>,
}

impl Encoder {
    pub fn start(path: &Path, (width, height): (u32, u32)) -> Result<Self> {
        let functions = functions().ok_or_else(|| {
            anyhow!(t(
                "este Windows no trae las funciones de video",
                "this Windows doesn't include the video features"
            ))
        })?;
        let path = HSTRING::from(path);
        let (frames, received) = sync_channel::<Frame>(QUEUE);
        let (ready, started) = sync_channel(1);
        let thread = std::thread::Builder::new()
            .name("video".into())
            .spawn(move || {
                let _library = Library::start(functions)?;
                let writer = match Writer::new(functions, &path, width, height) {
                    Ok(writer) => writer,
                    Err(e) => {
                        let _ = ready.send(Err(e));
                        return Ok(());
                    }
                };
                let _ = ready.send(Ok(()));
                for frame in received {
                    writer.write(&frame)?;
                }
                unsafe { writer.sink.Finalize() }.context("Finalize")
            })?;
        started.recv().context("video")??;
        Ok(Self { frames, thread })
    }

    /// Devuelve el cuadro si el codificador va retrasado, para probar luego.
    pub fn offer(&self, frame: Frame) -> Result<Option<Frame>> {
        match self.frames.try_send(frame) {
            Ok(()) => Ok(None),
            Err(TrySendError::Full(frame)) => Ok(Some(frame)),
            Err(TrySendError::Disconnected(_)) => Err(anyhow!(t(
                "el codificador de video se paró",
                "the video encoder stopped"
            ))),
        }
    }

    /// Escribe lo que falta y cierra el archivo.
    pub fn finish(self, last: Option<Frame>) -> Result<()> {
        if let Some(last) = last {
            // Si falló, el motivo lo da el hilo.
            let _ = self.frames.send(last);
        }
        drop(self.frames);
        self.thread
            .join()
            .map_err(|_| anyhow!("video"))?
            .context(t("no se pudo crear el video", "couldn't create the video"))
    }
}

struct Library(&'static Functions);

impl Library {
    fn start(functions: &'static Functions) -> Result<Self> {
        unsafe {
            let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
            (functions.startup)(MF_VERSION, MFSTARTUP_LITE).ok()?;
        }
        Ok(Self(functions))
    }
}

impl Drop for Library {
    fn drop(&mut self) {
        unsafe {
            let _ = (self.0.shutdown)();
            CoUninitialize();
        }
    }
}

struct Writer {
    functions: &'static Functions,
    sink: IMFSinkWriter,
    stream: u32,
}

/// Llama a una función que crea un objeto y lo entrega con su tipo.
unsafe fn create<T: Interface>(call: impl FnOnce(*mut Raw) -> HRESULT) -> Result<T> {
    let mut raw = std::ptr::null_mut();
    call(&mut raw).ok()?;
    Ok(unsafe { T::from_raw(raw) })
}

impl Writer {
    fn new(functions: &'static Functions, path: &HSTRING, width: u32, height: u32) -> Result<Self> {
        let pair = |a: u32, b: u32| u64::from(a) << 32 | u64::from(b);
        // Suficiente para que el texto se lea; un 1080p sale a unos 30 MB por minuto como mucho.
        let rate =
            (u64::from(width * height) * FRAMES as u64 * 7 / 100).clamp(1_000_000, 16_000_000);
        unsafe {
            let sink: IMFSinkWriter = create(|out| {
                let none = std::ptr::null_mut();
                (functions.writer)(PCWSTR(path.as_ptr()), none, none, out)
            })?;
            let kind = |format: &windows_core::GUID| -> Result<IMFMediaType> {
                let kind: IMFMediaType = create(|out| (functions.media_type)(out))?;
                kind.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)?;
                kind.SetGUID(&MF_MT_SUBTYPE, format)?;
                kind.SetUINT32(&MF_MT_INTERLACE_MODE, MFVideoInterlace_Progressive.0 as u32)?;
                kind.SetUINT64(&MF_MT_FRAME_SIZE, pair(width, height))?;
                kind.SetUINT64(&MF_MT_FRAME_RATE, pair(FRAMES as u32, 1))?;
                kind.SetUINT64(&MF_MT_PIXEL_ASPECT_RATIO, pair(1, 1))?;
                Ok(kind)
            };
            let output = kind(&MFVideoFormat_H264)?;
            output.SetUINT32(&MF_MT_AVG_BITRATE, rate as u32)?;
            output.SetUINT32(&MF_MT_MPEG2_PROFILE, eAVEncH264VProfile_High.0 as u32)?;
            let stream = sink.AddStream(&output)?;
            let input = kind(&MFVideoFormat_RGB32)?;
            // Positivo: la primera fila es la de arriba.
            input.SetUINT32(&MF_MT_DEFAULT_STRIDE, width * 4)?;
            sink.SetInputMediaType(stream, &input, None)?;
            sink.BeginWriting()?;
            Ok(Self {
                functions,
                sink,
                stream,
            })
        }
    }

    fn write(&self, frame: &Frame) -> Result<()> {
        let size = frame.pixels.len();
        unsafe {
            let buffer: IMFMediaBuffer = create(|out| (self.functions.buffer)(size as u32, out))?;
            let mut data = std::ptr::null_mut();
            buffer.Lock(&mut data, None, None)?;
            std::ptr::copy_nonoverlapping(frame.pixels.as_ptr(), data, size);
            buffer.Unlock()?;
            buffer.SetCurrentLength(size as u32)?;
            let sample: IMFSample = create(|out| (self.functions.sample)(out))?;
            sample.AddBuffer(&buffer)?;
            sample.SetSampleTime(frame.at)?;
            sample.SetSampleDuration(frame.length)?;
            Ok(self.sink.WriteSample(self.stream, &sample)?)
        }
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// Duración, tamaño y unos cuantos píxeles (azul, verde, rojo) del primer cuadro.
    pub fn read_back(path: &Path, points: &[(u32, u32)]) -> (i64, (u32, u32), Vec<[u8; 3]>) {
        unsafe {
            let _library = Library::start(functions().unwrap()).unwrap();
            let mut attributes = None;
            MFCreateAttributes(&mut attributes, 1).unwrap();
            let attributes = attributes.unwrap();
            attributes
                .SetUINT32(&MF_SOURCE_READER_ENABLE_VIDEO_PROCESSING, 1)
                .unwrap();
            let path = HSTRING::from(path);
            let reader = MFCreateSourceReaderFromURL(&path, &attributes).unwrap();
            let kind = MFCreateMediaType().unwrap();
            kind.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video).unwrap();
            kind.SetGUID(&MF_MT_SUBTYPE, &MFVideoFormat_RGB32).unwrap();
            let first = MF_SOURCE_READER_FIRST_VIDEO_STREAM.0 as u32;
            reader.SetCurrentMediaType(first, None, &kind).unwrap();
            let kind = reader.GetCurrentMediaType(first).unwrap();
            let size = kind.GetUINT64(&MF_MT_FRAME_SIZE).unwrap();
            let (w, h) = ((size >> 32) as u32, size as u32);
            let stride = kind.GetUINT32(&MF_MT_DEFAULT_STRIDE).unwrap_or(w * 4) as i32;
            // El lector rellena cada fila hasta un múltiplo de 16 píxeles.
            let pitch = w.next_multiple_of(16);

            let (mut pixels, mut end) = (Vec::new(), 0);
            loop {
                let (mut flags, mut sample) = (0, None);
                reader
                    .ReadSample(first, 0, None, Some(&mut flags), None, Some(&mut sample))
                    .unwrap();
                if let Some(sample) = sample {
                    end = sample.GetSampleTime().unwrap()
                        + sample.GetSampleDuration().unwrap_or_default();
                    if pixels.is_empty() {
                        let buffer = sample.ConvertToContiguousBuffer().unwrap();
                        let (mut data, mut length) = (std::ptr::null_mut(), 0);
                        buffer.Lock(&mut data, None, Some(&mut length)).unwrap();
                        let bytes = std::slice::from_raw_parts(data, length as usize);
                        for (x, y) in points {
                            let row = if stride < 0 { h - 1 - y } else { *y };
                            let at = (row * pitch + x) as usize * 4;
                            pixels.push([bytes[at], bytes[at + 1], bytes[at + 2]]);
                        }
                        buffer.Unlock().unwrap();
                    }
                }
                if flags & MF_SOURCE_READERF_ENDOFSTREAM.0 as u32 != 0 {
                    return (end, (w, h), pixels);
                }
            }
        }
    }

    pub fn close(a: [u8; 3], b: [u8; 3]) -> bool {
        a.iter().zip(b).all(|(a, b)| a.abs_diff(b) < 12)
    }

    #[test]
    fn sizes_are_even_and_accepted_by_windows() {
        assert_eq!(video_size(801, 601), (800, 600));
        assert_eq!(video_size(1920, 1080), (1920, 1080));
        for (w, h) in [(5760, 1080), (3840, 2560), (1200, 9000)] {
            let (vw, vh) = video_size(w, h);
            assert!(vw <= MAX_SIDE && vh <= MAX_SIDE && vw * vh <= MAX_AREA);
            assert!((vw as f32 / vh as f32 - w as f32 / h as f32).abs() < 0.05);
        }
    }

    #[test]
    fn a_video_keeps_time_colors_and_orientation() {
        let path = std::env::temp_dir().join(format!("nibshot-video ñ {}.mp4", std::process::id()));
        let (w, h) = (322, 182);
        // Rojo arriba, azul abajo, y blanco a la derecha.
        let picture = |x: u32, y: u32| match (x > 200, y < 90) {
            (true, _) => [255, 255, 255, 0],
            (_, true) => [40, 30, 220, 0],
            _ => [210, 90, 20, 0],
        };
        let pixels: Vec<u8> = (0..h)
            .flat_map(|y| (0..w).flat_map(move |x| picture(x, y)))
            .collect();
        let encoder = Encoder::start(&path, (w, h)).unwrap();
        // Quieto casi todo el rato: cuadros sueltos y de distinta duración.
        let lengths = [SECOND, SECOND / 2, SECOND / 30, SECOND];
        let mut at = 0;
        for length in lengths {
            let frame = Frame {
                pixels: pixels.clone(),
                at,
                length,
            };
            assert!(encoder.offer(frame).unwrap().is_none());
            at += length;
        }
        encoder.finish(None).unwrap();
        let points = [(50, 30), (50, 150), (300, 90)];
        let (end, size, colors) = read_back(&path, &points);
        std::fs::remove_file(&path).unwrap();
        assert_eq!(size, (w, h));
        assert!((end - at).abs() < SECOND / 10, "{end} {at}");
        assert!(close(colors[0], [40, 30, 220]), "{colors:?}");
        assert!(close(colors[1], [210, 90, 20]), "{colors:?}");
        assert!(close(colors[2], [255, 255, 255]), "{colors:?}");
    }
}
