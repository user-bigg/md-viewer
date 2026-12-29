use std::{env, fs, path::Path};

fn main() {
    let source = "bundle/Info.plist";
    println!("cargo:rerun-if-changed={source}");
    let version = env::var("CARGO_PKG_VERSION").expect("cargo sets the version");
    let folder = env::var("OUT_DIR").expect("cargo sets the output folder");
    let target = Path::new(&folder).join("Info.plist");
    let plist = fs::read_to_string(source).expect("the bundle has a description");
    fs::write(&target, plist.replace("VERSION", &version)).expect("the output folder is writable");
    println!(
        "cargo:rustc-link-arg-bins=-Wl,-sectcreate,__TEXT,__info_plist,{}",
        target.display()
    );
}
