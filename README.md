# Nibshot

**Capture, annotate and drag it anywhere.** A small, native Windows app for screenshots. Everything stays on your computer.

<p align="center">
  <a href="https://apps.microsoft.com/detail/9P1RBSLL42QM"><img src="https://img.shields.io/badge/Get_it_free-Microsoft_Store-FFB833?style=for-the-badge" alt="Get it free from the Microsoft Store" height="40"></a>
  <a href="https://ko-fi.com/godintools"><img src="https://img.shields.io/badge/Buy_me_a_coffee-FF5E5B?style=for-the-badge&logo=kofi&logoColor=white" alt="Buy me a coffee on Ko-fi" height="40"></a>
</p>

<p align="center">
  <img src="https://img.shields.io/badge/Windows_10_%7C_11-x64-4A4F5C" alt="Windows 10 and 11, x64">
  <img src="https://img.shields.io/badge/written_in-Rust-4A4F5C?logo=rust&logoColor=white" alt="Written in Rust">
  <a href="LICENSE"><img src="https://img.shields.io/badge/license-MIT-4A4F5C" alt="MIT license"></a>
  <a href="PRIVACY.md"><img src="https://img.shields.io/badge/telemetry-none-4A4F5C" alt="No telemetry"></a>
</p>

![Nibshot](docs/nibshot-en.png)

[Español más abajo](#español)

## Features

- Capture an area or a window with a global shortcut (Ctrl + PrtScn by default), with a magnifier for exact pixels.
- Scrolling capture for long pages and chats: press D while capturing.
- Record an area as an MP4 video, without sound, for up to 10 minutes: press V while capturing.
- Arrows, text, shapes, clouds, freehand, highlighter, numbered steps and stamps that look good without any setup.
- Pixelate, blur or cover private details, or let Nibshot suggest emails, phones, cards and more for you to review. The original pixels are not in the exported image.
- Smart eraser: drag a box or click a polygon, and it is filled with the surrounding colors. Best on plain backgrounds and gradients.
- Drag the tab at the bottom into another app to drop the finished image there. The window steps aside meanwhile.
- Copy the image, or just the text you pick inside it, using the recognition built into Windows.
- Zoom and pan, and change every main shortcut in Preferences. Letters pick the tools: R rectangle, A arrow, T text…
- Optionally keep a copy of every finished capture in a folder (off by default).
- Native and light: written in Rust with [GPUI](https://crates.io/crates/gpui), no browser inside.
- In English and Spanish, following the language of Windows.
- No accounts, no telemetry, no network. See the [privacy policy](PRIVACY.md).

## Build

Needs 64-bit Windows 10 or 11, [Rust](https://rustup.rs) and the Visual Studio C++ Build Tools.

```powershell
cargo build --release -p nibshot
```

The program is created at `target\release\nibshot.exe`. Run the tests with `cargo test --workspace`.

The code comments are in Spanish. `crates/core` holds the drawing logic, `crates/win` talks to Windows and `crates/app` is the interface.

## Español

**Captura, anota y arrastra a donde quieras.** Una app pequeña y nativa de Windows para tus capturas. Todo se queda en tu equipo.

<p align="center">
  <a href="https://apps.microsoft.com/detail/9P1RBSLL42QM"><img src="https://img.shields.io/badge/Desc%C3%A1rgala_gratis-Microsoft_Store-FFB833?style=for-the-badge" alt="Descárgala gratis en la Microsoft Store" height="40"></a>
  <a href="https://ko-fi.com/godintools"><img src="https://img.shields.io/badge/Inv%C3%ADtame_un_caf%C3%A9-FF5E5B?style=for-the-badge&logo=kofi&logoColor=white" alt="Invítame un café en Ko-fi" height="40"></a>
</p>

![Nibshot en español](docs/nibshot-es.png)

- Captura una zona o una ventana con un atajo global (Ctrl + Impr Pant) y una lupa para el píxel exacto.
- Captura con desplazamiento para páginas y chats largos: pulsa D al capturar.
- Graba una zona en video MP4, sin sonido y hasta 10 minutos: pulsa V al capturar.
- Flechas, texto, formas, nubes, mano alzada, resaltador, pasos numerados y sellos, bonitos sin configurar nada.
- Pixela, desenfoca o tapa lo privado, o deja que Nibshot te proponga correos, teléfonos, tarjetas y más para que los revises. Los píxeles originales no van en la imagen exportada.
- Borrador inteligente: arrastra un recuadro o marca un polígono y se rellena con los colores de alrededor. Ideal en fondos lisos y degradados.
- Arrastra la pestaña de abajo a otra app para soltar ahí la imagen terminada. La ventana se aparta mientras tanto.
- Copia la imagen, o solo el texto que elijas en ella, con el reconocimiento incluido en Windows.
- Acerca y mueve la imagen, y cambia los atajos principales en Preferencias. Las letras eligen herramienta: R recuadro, A flecha, T texto…
- Si quieres, guarda sola una copia de cada captura terminada en una carpeta (viene apagado).
- Sin cuentas, sin telemetría y sin conexión. Mira la [política de privacidad](PRIVACY.md).

Para compilarla: `cargo build --release -p nibshot`, con Rust y las Build Tools de C++ de Visual Studio.

## Support / Apoyo

Nibshot is free. If it helps you, you can [buy me a coffee on Ko-fi](https://ko-fi.com/godintools).

Nibshot es gratis. Si te sirve, puedes [invitarme un café en Ko-fi](https://ko-fi.com/godintools).

## License / Licencia

[MIT](LICENSE)
