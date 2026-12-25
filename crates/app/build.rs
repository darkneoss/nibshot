fn main() {
    println!("cargo:rerun-if-changed=assets/icono.ico");
    let mut resource = winresource::WindowsResource::new();
    // GPUI usa el icono número 1 para la ventana.
    resource.set_icon_with_id("assets/icono.ico", "1");
    resource.compile().expect("no se pudo incluir el icono");
}
