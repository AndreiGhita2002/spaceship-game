//! Puts the ships of `res/ships` into the program, for where there is no such folder, like in browsers.

use std::{env, fmt::Write, fs, path::PathBuf};

fn main() {
    let folder = PathBuf::from(env::var("CARGO_MANIFEST_DIR").unwrap()).join("../../res/ships");
    println!("cargo:rerun-if-changed={}", folder.display());
    let mut files: Vec<PathBuf> = fs::read_dir(&folder)
        .expect("there is a folder with ships")
        .map(|file| file.unwrap().path())
        .filter(|path| path.extension().is_some_and(|extension| extension == "json"))
        .collect();
    files.sort();
    let mut list = String::from("pub const SHIPS: &[(&str, &str)] = &[\n");
    for path in files {
        let path = path.canonicalize().unwrap();
        println!("cargo:rerun-if-changed={}", path.display());
        let name = path.file_stem().unwrap().to_string_lossy().into_owned();
        writeln!(list, "    ({name:?}, include_str!({:?})),", path.display().to_string()).unwrap();
    }
    list += "];\n";
    fs::write(PathBuf::from(env::var("OUT_DIR").unwrap()).join("ships.rs"), list).unwrap();
}
