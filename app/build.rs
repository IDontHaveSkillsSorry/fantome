//! Icône du programme, et module de la barre glissé dans l'exe quand on fabrique l'installateur.
use std::path::PathBuf;

fn main() {
    let here = PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").unwrap());
    let res = here.join("assets").join("fantome.res");
    println!("cargo:rerun-if-changed={}", res.display());
    println!("cargo:rustc-link-arg-bins={}", res.display());

    // `FANTOME_TAP` : chemin du module compilé. Absent (cas normal), l'exe n'est pas un installateur.
    println!("cargo:rerun-if-env-changed=FANTOME_TAP");
    let out = PathBuf::from(std::env::var("OUT_DIR").unwrap()).join("tap.dll");
    match std::env::var("FANTOME_TAP") {
        Ok(p) => {
            println!("cargo:rerun-if-changed={p}");
            std::fs::copy(&p, &out).expect("module de la barre introuvable");
        }
        Err(_) => std::fs::write(&out, []).unwrap(),
    }
}
