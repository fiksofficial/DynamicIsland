//! Emit three standard Win32 resources without requiring rc.exe or a temporary .rc script.
use std::{env, fs, path::PathBuf};

/// A .res record has a DWORD-aligned payload and a 32-byte header for integer IDs.
fn resource(out: &mut Vec<u8>, kind: u16, id: u16, bytes: &[u8]) {
    let len = u32::try_from(bytes.len()).expect("resource too large");
    out.extend(len.to_le_bytes());
    out.extend(32u32.to_le_bytes());
    let flags = if kind == 0 { 0 } else { 0x1030 };
    for word in [0xffff, kind, 0xffff, id, 0, 0, flags, 0, 0, 0, 0, 0] {
        out.extend(word.to_le_bytes());
    }
    out.extend_from_slice(bytes);
    out.resize(out.len().next_multiple_of(4), 0);
}

fn main() {
    println!("cargo:rerun-if-changed=app.manifest");
    println!("cargo:rerun-if-changed=Gadgets/Island.png");
    if !env::var("TARGET").is_ok_and(|t| t.ends_with("windows-msvc")) {
        return;
    }
    let mut out = Vec::new();
    resource(&mut out, 0, 0, &[]); // Signature
    resource(&mut out, 24, 1, include_bytes!("app.manifest"));
    let png = include_bytes!("Gadgets/Island.png");
    resource(&mut out, 3, 1, png);
    // GRPICONDIR, one 256 x 256 RGBA entry. Zero width/height encode 256 pixels.
    let mut group = vec![0, 0, 1, 0, 1, 0, 0, 0, 0, 0, 1, 0, 32, 0];
    group.extend((png.len() as u32).to_le_bytes());
    group.extend(1u16.to_le_bytes());
    resource(&mut out, 14, 1, &group);
    let path = PathBuf::from(env::var_os("OUT_DIR").unwrap()).join("island.res");
    fs::write(&path, out).expect("write Win32 resources");
    // Use the OS universal CRT and embed the small compiler runtime so a portable
    // copy works without installing the Visual C++ Redistributable.
    println!("cargo:rustc-link-arg-bin=DynamicIsland=/NODEFAULTLIB:vcruntime.lib");
    println!("cargo:rustc-link-arg-bin=DynamicIsland=/DEFAULTLIB:libvcruntime.lib");
    println!("cargo:rustc-link-arg-bin=DynamicIsland=/MANIFEST:NO");
    println!("cargo:rustc-link-arg-bin=DynamicIsland={}", path.display());
}
