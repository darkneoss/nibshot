# Nibshot

**Capture, annotate and drag it anywhere.** A small, native Windows app for screenshots. Everything stays on your computer.

![Nibshot](docs/nibshot-en.png)

[Español más abajo](#español)

## Features

- Capture an area or a window with a global shortcut (Ctrl + PrtScn by default), with a magnifier for exact pixels.
- Arrows, text, shapes, clouds, freehand, highlighter and numbered steps that look good without any setup.
- Pixelate, blur or cover private details. The original pixels are not in the exported image.
- Drag the tab at the bottom into another app to drop the finished image there.
- Copy the image, or the text inside it, using the recognition built into Windows.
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

![Nibshot en español](docs/nibshot-es.png)

- Captura una zona o una ventana con un atajo global (Ctrl + Impr Pant) y una lupa para el píxel exacto.
- Flechas, texto, formas, nubes, mano alzada, resaltador y pasos numerados, bonitos sin configurar nada.
- Pixela, desenfoca o tapa lo privado. Los píxeles originales no van en la imagen exportada.
- Arrastra la pestaña de abajo a otra app para soltar ahí la imagen terminada.
- Copia la imagen, o el texto que contiene, con el reconocimiento incluido en Windows.
- Sin cuentas, sin telemetría y sin conexión. Mira la [política de privacidad](PRIVACY.md).

Para compilarla: `cargo build --release -p nibshot`, con Rust y las Build Tools de C++ de Visual Studio.

## License / Licencia

[MIT](LICENSE)
