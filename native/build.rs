fn main() {
    println!("cargo:rustc-check-cfg=cfg(kiku_packed)");
    println!("cargo:rustc-cfg=kiku_packed");
}
