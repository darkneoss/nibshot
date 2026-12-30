//! Une capturas ya hechas, para probar con páginas de verdad:
//! `cargo run -p nibshot-core --example unir -- salida.png 1.png 2.png …`

use nibshot_core::stitch::Stitcher;

fn main() -> anyhow::Result<()> {
    let mut paths = std::env::args().skip(1);
    let mut next = || paths.next();
    let output = next().ok_or_else(|| anyhow::anyhow!("falta la salida"))?;
    let first = next().ok_or_else(|| anyhow::anyhow!("falta la primera captura"))?;
    let mut stitcher = Stitcher::new(image::open(first)?.into_rgba8());
    while let Some(path) = next() {
        let started = std::time::Instant::now();
        let step = stitcher.add(image::open(&path)?.into_rgba8());
        println!("{path}: {step:?} en {:?}", started.elapsed());
    }
    let image = stitcher.finish();
    println!("{} × {}", image.width(), image.height());
    Ok(image.save(output)?)
}
