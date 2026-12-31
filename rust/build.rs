//! Pure-Rust zero-dependency Windows x64 COFF `.rsrc` resource embedder.
//! Embeds `assets/eve-o-next.ico` as RT_GROUP_ICON (ID 1) + RT_ICON (IDs 1..=N)
//! so Windows Explorer, Taskbar, Alt-Tab, and System Tray all display the custom icon.
//! RT_VERSION uses the same Cargo version as the tray and --version.

use std::env;
use std::fs;
use std::path::PathBuf;

struct IconEntry {
    width: u8,
    height: u8,
    color_count: u8,
    reserved: u8,
    planes: u16,
    bit_count: u16,
    bytes: Vec<u8>,
}

fn parse_ico(data: &[u8]) -> Vec<IconEntry> {
    assert!(data.len() >= 6, "Invalid ICO header");
    let count = u16::from_le_bytes([data[4], data[5]]) as usize;
    assert!(count > 0 && data.len() >= 6 + count * 16, "Invalid ICO directory");
    let mut entries = Vec::with_capacity(count);
    for i in 0..count {
        let off = 6 + i * 16;
        let bytes_in_res = u32::from_le_bytes([data[off + 8], data[off + 9], data[off + 10], data[off + 11]]) as usize;
        let image_offset = u32::from_le_bytes([data[off + 12], data[off + 13], data[off + 14], data[off + 15]]) as usize;
        assert!(image_offset + bytes_in_res <= data.len(), "ICO image out of bounds");
        entries.push(IconEntry {
            width: data[off],
            height: data[off + 1],
            color_count: data[off + 2],
            reserved: data[off + 3],
            planes: u16::from_le_bytes([data[off + 4], data[off + 5]]),
            bit_count: u16::from_le_bytes([data[off + 6], data[off + 7]]),
            bytes: data[image_offset..image_offset + bytes_in_res].to_vec(),
        });
    }
    entries
}

fn push_u16(buf: &mut Vec<u8>, v: u16) {
    buf.extend_from_slice(&v.to_le_bytes());
}
fn push_u32(buf: &mut Vec<u8>, v: u32) {
    buf.extend_from_slice(&v.to_le_bytes());
}
fn align4(buf: &mut Vec<u8>) {
    while buf.len() % 4 != 0 {
        buf.push(0);
    }
}

// VERSIONINFO nodes have a byte length, value length (UTF-16 units for text),
// type, terminated UTF-16 key, and DWORD-aligned value and child blocks.
fn version_blob() -> Vec<u8> {
    fn utf16(buf: &mut Vec<u8>, text: &str) {
        for unit in text.encode_utf16().chain([0]) { push_u16(buf, unit); }
    }
    fn node(buf: &mut Vec<u8>, key: &str, len: u16, kind: u16, body: impl FnOnce(&mut Vec<u8>)) {
        align4(buf);
        let start = buf.len();
        push_u16(buf, 0);
        push_u16(buf, len);
        push_u16(buf, kind);
        utf16(buf, key);
        align4(buf);
        body(buf);
        let size = u16::try_from(buf.len() - start).unwrap();
        buf[start..start + 2].copy_from_slice(&size.to_le_bytes());
    }
    let version = env!("CARGO_PKG_VERSION");
    let major: u16 = env!("CARGO_PKG_VERSION_MAJOR").parse().unwrap();
    let minor: u16 = env!("CARGO_PKG_VERSION_MINOR").parse().unwrap();
    let patch: u16 = env!("CARGO_PKG_VERSION_PATCH").parse().unwrap();
    let ms = (major as u32) << 16 | minor as u32;
    let ls = (patch as u32) << 16;
    let mut out = Vec::new();
    node(&mut out, "VS_VERSION_INFO", 52, 0, |b| {
        // VS_FIXEDFILEINFO: signature, format, file/product versions, flags,
        // NT/Win32, application, subtype and timestamp.
        for value in [0xFEEF04BD, 0x10000, ms, ls, ms, ls, 0x3f, 0, 0x40004, 1, 0, 0, 0] {
            push_u32(b, value);
        }
        node(b, "StringFileInfo", 0, 1, |b| node(b, "040904B0", 0, 1, |b| {
            for (key, value) in [
                ("FileVersion", version),
                ("ProductVersion", version),
                ("ProductName", "EVE-O Next"),
                ("FileDescription", "EVE-O Next - EVE Online multi-client window manager"),
                ("CompanyName", env!("CARGO_PKG_AUTHORS")),
                ("LegalCopyright", concat!("Copyright © 2026 ", env!("CARGO_PKG_AUTHORS"))),
                ("InternalName", env!("CARGO_PKG_NAME")),
                ("OriginalFilename", concat!(env!("CARGO_PKG_NAME"), ".exe")),
                ("Comments", env!("CARGO_PKG_REPOSITORY")),
            ] {
                node(b, key, value.encode_utf16().count() as u16 + 1, 1, |b| utf16(b, value));
            }
        }));
        node(b, "VarFileInfo", 0, 1, |b| node(b, "Translation", 4, 0, |b| {
            push_u16(b, 0x0409);
            push_u16(b, 1200);
        }));
    });
    out
}

/// Write IMAGE_RESOURCE_DIRECTORY (16 bytes) with `num_id` ID entries.
fn push_res_dir(buf: &mut Vec<u8>, num_id: u16) {
    push_u32(buf, 0); // Characteristics
    push_u32(buf, 0); // TimeDateStamp
    push_u16(buf, 0); // MajorVersion
    push_u16(buf, 0); // MinorVersion
    push_u16(buf, 0); // NumberOfNamedEntries
    push_u16(buf, num_id);
}

fn build_rsrc_coff_x64(entries: &[IconEntry]) -> Vec<u8> {
    let n = entries.len();
    assert!(n > 0 && n <= 64);

    // Build GRPICONDIR blob (6 + 14 * N bytes)
    let mut group_blob = Vec::with_capacity(6 + 14 * n);
    push_u16(&mut group_blob, 0); // idReserved
    push_u16(&mut group_blob, 1); // idType = ICON
    push_u16(&mut group_blob, n as u16);
    for (i, e) in entries.iter().enumerate() {
        group_blob.push(e.width);
        group_blob.push(e.height);
        group_blob.push(e.color_count);
        group_blob.push(e.reserved);
        push_u16(&mut group_blob, if e.planes == 0 { 1 } else { e.planes });
        push_u16(&mut group_blob, if e.bit_count == 0 { 32 } else { e.bit_count });
        push_u32(&mut group_blob, e.bytes.len() as u32);
        push_u16(&mut group_blob, (i + 1) as u16); // nId referencing RT_ICON ID 1..=N
    }

    // Sorted resource tree: type -> ID -> language -> data entry -> payload.
    let version = version_blob();
    let type_icon_off = 16 + 3 * 8;
    let type_grp_off = type_icon_off + 16 + n * 8;
    let type_ver_off = type_grp_off + 24;
    let lang_icon_base = type_ver_off + 24;
    let data_icon_base = lang_icon_base + (n + 2) * 24;
    let payload_base = data_icon_base + (n + 2) * 16;

    let mut rsrc = Vec::new();

    // 1. Root dir
    push_res_dir(&mut rsrc, 3);
    push_u32(&mut rsrc, 3); // RT_ICON
    push_u32(&mut rsrc, 0x8000_0000 | (type_icon_off as u32));
    push_u32(&mut rsrc, 14); // RT_GROUP_ICON
    push_u32(&mut rsrc, 0x8000_0000 | (type_grp_off as u32));
    push_u32(&mut rsrc, 16); // RT_VERSION
    push_u32(&mut rsrc, 0x8000_0000 | (type_ver_off as u32));
    assert_eq!(rsrc.len(), type_icon_off);

    // 2. RT_ICON dir
    push_res_dir(&mut rsrc, n as u16);
    for i in 0..n {
        push_u32(&mut rsrc, (i + 1) as u32);
        push_u32(&mut rsrc, 0x8000_0000 | ((lang_icon_base + i * 24) as u32));
    }
    assert_eq!(rsrc.len(), type_grp_off);

    // RT_GROUP_ICON and RT_VERSION each have a single ID.
    for i in n..n + 2 {
        push_res_dir(&mut rsrc, 1);
        push_u32(&mut rsrc, 1);
        push_u32(&mut rsrc, 0x8000_0000 | ((lang_icon_base + i * 24) as u32));
    }
    assert_eq!(rsrc.len(), lang_icon_base);

    for i in 0..n + 2 {
        push_res_dir(&mut rsrc, 1);
        push_u32(&mut rsrc, 0x0409); // en-US
        push_u32(&mut rsrc, (data_icon_base + i * 16) as u32);
    }
    assert_eq!(rsrc.len(), data_icon_base);

    // Relocations (one IMAGE_REL_AMD64_ADDR32NB per IMAGE_RESOURCE_DATA_ENTRY.OffsetToData)
    let mut relocs: Vec<u32> = Vec::with_capacity(n + 2);
    let blobs = entries.iter().map(|e| &e.bytes).chain([&group_blob, &version]);
    let mut offset = payload_base;
    for blob in blobs.clone() {
        relocs.push(rsrc.len() as u32);
        push_u32(&mut rsrc, offset as u32);
        push_u32(&mut rsrc, blob.len() as u32);
        push_u32(&mut rsrc, 0); // CodePage
        push_u32(&mut rsrc, 0); // Reserved
        offset = (offset + blob.len() + 3) & !3;
    }
    assert_eq!(rsrc.len(), payload_base);

    for blob in blobs {
        rsrc.extend_from_slice(blob);
        align4(&mut rsrc);
    }
    assert_eq!(rsrc.len(), offset);

    // Assemble COFF x86_64 object file:
    // [20B File Header][40B Section Header][rsrc data][10B * relocs][18B 1 symbol][4B string table]
    let ptr_raw_data: u32 = 20 + 40;
    let ptr_relocs: u32 = ptr_raw_data + (rsrc.len() as u32);
    let ptr_symtab: u32 = ptr_relocs + (relocs.len() as u32) * 10;

    let mut obj = Vec::with_capacity(ptr_symtab as usize + 32);

    // COFF File Header (20 bytes)
    push_u16(&mut obj, 0x8664); // IMAGE_FILE_MACHINE_AMD64
    push_u16(&mut obj, 1);      // NumberOfSections
    push_u32(&mut obj, 0);      // TimeDateStamp
    push_u32(&mut obj, ptr_symtab);
    push_u32(&mut obj, 1);      // NumberOfSymbols
    push_u16(&mut obj, 0);      // SizeOfOptionalHeader
    push_u16(&mut obj, 0);      // Characteristics

    // Section Header ".rsrc" (40 bytes)
    obj.extend_from_slice(b".rsrc\0\0\0");
    push_u32(&mut obj, 0);                    // VirtualSize
    push_u32(&mut obj, 0);                    // VirtualAddress
    push_u32(&mut obj, rsrc.len() as u32);    // SizeOfRawData
    push_u32(&mut obj, ptr_raw_data);         // PointerToRawData
    push_u32(&mut obj, ptr_relocs);           // PointerToRelocations
    push_u32(&mut obj, 0);                    // PointerToLinenumbers
    push_u16(&mut obj, relocs.len() as u16);  // NumberOfRelocations
    push_u16(&mut obj, 0);                    // NumberOfLinenumbers
    push_u32(&mut obj, 0x4000_0040);          // IMAGE_SCN_CNT_INITIALIZED_DATA | IMAGE_SCN_MEM_READ

    // Section raw data
    obj.extend_from_slice(&rsrc);

    // Relocation entries (10 bytes each): IMAGE_REL_AMD64_ADDR32NB = 0x0003
    for rel_off in relocs {
        push_u32(&mut obj, rel_off);
        push_u32(&mut obj, 0);      // SymbolTableIndex = 0 (".rsrc")
        push_u16(&mut obj, 0x0003); // IMAGE_REL_AMD64_ADDR32NB
    }

    // Symbol table: 1 section symbol ".rsrc" (18 bytes)
    obj.extend_from_slice(b".rsrc\0\0\0");
    push_u32(&mut obj, 0); // Value
    push_u16(&mut obj, 1); // SectionNumber (1-based)
    push_u16(&mut obj, 0); // Type
    obj.push(3);           // StorageClass = IMAGE_SYM_CLASS_STATIC
    obj.push(0);           // NumberOfAuxSymbols

    // Empty string table (4-byte length = 4)
    push_u32(&mut obj, 4);

    obj
}

fn main() {
    let manifest_dir = PathBuf::from(env::var("CARGO_MANIFEST_DIR").unwrap());
    let ico_path = manifest_dir.join("assets").join("eve-o-next.ico");
    println!("cargo:rerun-if-changed={}", ico_path.display());

    let ico_data = fs::read(&ico_path).expect("Failed to read assets/eve-o-next.ico");
    let entries = parse_ico(&ico_data);
    let coff = build_rsrc_coff_x64(&entries);

    let out_dir = PathBuf::from(env::var("OUT_DIR").unwrap());
    let obj_path = out_dir.join("eve_o_next_icon_rsrc.o");
    fs::write(&obj_path, coff).expect("Failed to write COFF .rsrc object");

    println!("cargo:rustc-link-arg={}", obj_path.display());
}
