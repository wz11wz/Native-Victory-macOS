//! Writes the DXIL bytes `translate_with` produces for every container of a folder:
//! `cargo run --release -p victory-shader --example dump_dxil -- <in-folder> <out-folder>`.

use std::path::PathBuf;
use victory_shader::emit::{Options, translate_with};

fn main() {
    let mut args = std::env::args().skip(1);
    let dir = args.next().expect("in folder");
    let out = PathBuf::from(args.next().expect("out folder"));
    std::fs::create_dir_all(&out).unwrap();
    let options = Options { wave32_host: true, zero_copy_memory: true, ..Default::default() };
    for entry in std::fs::read_dir(&dir).unwrap() {
        let path = entry.unwrap().path();
        if path.extension().is_none_or(|e| e != "bin") {
            continue;
        }
        let name = path.file_stem().unwrap().to_string_lossy().into_owned();
        let container = std::fs::read(&path).unwrap();
        match translate_with(&container, options) {
            Ok(hs) if !hs.dxil.is_empty() => {
                std::fs::write(out.join(format!("{name}.dxil")), &hs.dxil).unwrap();
                println!("{name} ok {} bytes", hs.dxil.len());
            }
            Ok(_) => println!("{name} empty dxil"),
            Err(e) => println!("{name} refused: {e}"),
        }
    }
}
