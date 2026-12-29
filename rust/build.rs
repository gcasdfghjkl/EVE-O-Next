//! Pure-Rust zero-dependency Windows x64 COFF `.rsrc` resource embedder.
//! Embeds `assets/eve-o-next.ico` as RT_GROUP_ICON (ID 1) + RT_ICON (IDs 1..=N)
//! so Windows Explorer, Taskbar, Alt-Tab, and System Tray all display the custom icon.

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

    // Layout of `.rsrc` section:
    // 1. Root directory (2 entries: Type 3 = RT_ICON, Type 14 = RT_GROUP_ICON)
    // 2. Type 3 (RT_ICON) directory (N entries: IDs 1..=N)
    // 3. Type 14 (RT_GROUP_ICON) directory (1 entry: ID 1)
    // 4. N language directories for RT_ICON (each 1 entry: 0x0409)
    // 5. 1 language directory for RT_GROUP_ICON (1 entry: 0x0409)
    // 6. N IMAGE_RESOURCE_DATA_ENTRY for RT_ICON (each 16 bytes)
    // 7. 1 IMAGE_RESOURCE_DATA_ENTRY for RT_GROUP_ICON (16 bytes)
    // 8. Raw payload blobs (aligned to 4 bytes)

    let root_off = 0usize;
    let type_icon_off = root_off + 16 + 2 * 8; // 32
    let type_grp_off = type_icon_off + 16 + n * 8;
    let lang_icon_base = type_grp_off + 16 + 1 * 8;
    let lang_grp_off = lang_icon_base + n * (16 + 8);
    let data_icon_base = lang_grp_off + (16 + 8);
    let data_grp_off = data_icon_base + n * 16;
    let payload_base = data_grp_off + 16;

    let mut rsrc = Vec::new();

    // 1. Root dir
    push_res_dir(&mut rsrc, 2);
    push_u32(&mut rsrc, 3); // RT_ICON
    push_u32(&mut rsrc, 0x8000_0000 | (type_icon_off as u32));
    push_u32(&mut rsrc, 14); // RT_GROUP_ICON
    push_u32(&mut rsrc, 0x8000_0000 | (type_grp_off as u32));
    assert_eq!(rsrc.len(), type_icon_off);

    // 2. RT_ICON dir
    push_res_dir(&mut rsrc, n as u16);
    for i in 0..n {
        push_u32(&mut rsrc, (i + 1) as u32);
        push_u32(&mut rsrc, 0x8000_0000 | ((lang_icon_base + i * 24) as u32));
    }
    assert_eq!(rsrc.len(), type_grp_off);

    // 3. RT_GROUP_ICON dir
    push_res_dir(&mut rsrc, 1);
    push_u32(&mut rsrc, 1); // Group Icon ID = 1
    push_u32(&mut rsrc, 0x8000_0000 | (lang_grp_off as u32));
    assert_eq!(rsrc.len(), lang_icon_base);

    // 4. Language dirs for RT_ICON
    for i in 0..n {
        push_res_dir(&mut rsrc, 1);
        push_u32(&mut rsrc, 0x0409); // en-US
        push_u32(&mut rsrc, (data_icon_base + i * 16) as u32);
    }
    assert_eq!(rsrc.len(), lang_grp_off);

    // 5. Language dir for RT_GROUP_ICON
    push_res_dir(&mut rsrc, 1);
    push_u32(&mut rsrc, 0x0409);
    push_u32(&mut rsrc, data_grp_off as u32);
    assert_eq!(rsrc.len(), data_icon_base);

    // Precompute payload offsets
    let mut cur_payload = payload_base;
    let mut icon_payload_offs = Vec::with_capacity(n);
    for e in entries {
        icon_payload_offs.push(cur_payload);
        cur_payload += e.bytes.len();
        cur_payload = (cur_payload + 3) & !3;
    }
    let grp_payload_off = cur_payload;

    // Relocations (one IMAGE_REL_AMD64_ADDR32NB per IMAGE_RESOURCE_DATA_ENTRY.OffsetToData)
    let mut relocs: Vec<u32> = Vec::with_capacity(n + 1);

    // 6. Data entries for RT_ICON
    for (i, e) in entries.iter().enumerate() {
        relocs.push(rsrc.len() as u32);
        push_u32(&mut rsrc, icon_payload_offs[i] as u32); // offset within .rsrc (relocated by ADDR32NB)
        push_u32(&mut rsrc, e.bytes.len() as u32);
        push_u32(&mut rsrc, 0); // CodePage
        push_u32(&mut rsrc, 0); // Reserved
    }
    assert_eq!(rsrc.len(), data_grp_off);

    // 7. Data entry for RT_GROUP_ICON
    relocs.push(rsrc.len() as u32);
    push_u32(&mut rsrc, grp_payload_off as u32);
    push_u32(&mut rsrc, group_blob.len() as u32);
    push_u32(&mut rsrc, 0);
    push_u32(&mut rsrc, 0);
    assert_eq!(rsrc.len(), payload_base);

    // 8. Payloads
    for e in entries {
        rsrc.extend_from_slice(&e.bytes);
        align4(&mut rsrc);
    }
    assert_eq!(rsrc.len(), grp_payload_off);
    rsrc.extend_from_slice(&group_blob);
    align4(&mut rsrc);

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
