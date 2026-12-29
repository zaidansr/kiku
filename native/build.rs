fn main() {
    println!("cargo:rustc-check-cfg=cfg(kotobar_packed)");
    println!("cargo:rustc-cfg=kotobar_packed");
}
