//! Lee imágenes y enseña cada palabra y lo que se propondría ocultar.
//! `cargo run -p nibshot-win --example leer -- imagen.png…`

fn main() -> anyhow::Result<()> {
    for path in std::env::args().skip(1) {
        let image = nibshot_core::load::decode(&std::fs::read(&path)?)?;
        let words = nibshot_win::ocr::read(&image)?;
        println!("== {path}");
        for line in words.all_text().lines() {
            println!("  {line}");
        }
        for found in nibshot_core::privacy::find(&words) {
            println!("  -> {}", words.text(&found));
        }
    }
    Ok(())
}
