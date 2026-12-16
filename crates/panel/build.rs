//! Puts the icon and the name of the program in its file.

fn main() {
    println!("cargo:rerun-if-changed=icone.ico");
    let mut r = winresource::WindowsResource::new();
    r.set_icon("icone.ico")
        .set("FileDescription", "Configurações do Kraken")
        .set("ProductName", "Kraken");
    if let Err(e) = r.compile() {
        println!("cargo:warning=sem ícone: {e}");
    }
}
