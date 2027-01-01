// Pure-Rust Windows PE/COFF `.rsrc` icon resource emitter shared by `build.rs`
// and `gui/build.rs`. Emits `RT_ICON` (type 3, IDs 1..=N) and `RT_GROUP_ICON`
// (type 14, ID 1) with no external crates or host resource compilers required.

use std::{
    env, fs,
    path::{Path, PathBuf},
};

const RT_ICON: u32 = 3;
const RT_GROUP_ICON: u32 = 14;
const LANG_EN_US: u32 = 0x0409;
const SUBDIR_FLAG: u32 = 0x8000_0000;

const IMAGE_FILE_MACHINE_I386: u16 = 0x014c;
const IMAGE_FILE_MACHINE_AMD64: u16 = 0x8664;
const IMAGE_FILE_MACHINE_ARM64: u16 = 0xaa64;

const IMAGE_REL_I386_DIR32NB: u16 = 0x0007;
const IMAGE_REL_AMD64_ADDR32NB: u16 = 0x0003;
const IMAGE_REL_ARM64_ADDR32NB: u16 = 0x0002;

// IMAGE_SCN_CNT_INITIALIZED_DATA | IMAGE_SCN_MEM_READ | IMAGE_SCN_ALIGN_4BYTES
const RSRC_CHARACTERISTICS: u32 = 0x4030_0040;
const IMAGE_SYM_CLASS_STATIC: u8 = 3;
const IMAGE_SYM_ABSOLUTE: i16 = -1;

struct IconFrame<'a> {
    width: u8,
    height: u8,
    color_count: u8,
    reserved: u8,
    planes: u16,
    bit_count: u16,
    data: &'a [u8],
}

pub fn embed_windows_icon(ico_path: &Path) {
    println!("cargo:rerun-if-changed={}", ico_path.display());
    if env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }

    let arch = env::var("CARGO_CFG_TARGET_ARCH").expect("CARGO_CFG_TARGET_ARCH");
    let ico_bytes = fs::read(ico_path)
        .unwrap_or_else(|e| panic!("read Windows icon {}: {e}", ico_path.display()));
    let coff = build_icon_coff(&ico_bytes, &arch);

    let out_dir = PathBuf::from(env::var_os("OUT_DIR").expect("OUT_DIR"));
    let obj_path = out_dir.join("iroh-toolbox-icon.obj");
    fs::write(&obj_path, coff)
        .unwrap_or_else(|e| panic!("write Windows icon object {}: {e}", obj_path.display()));
    println!("cargo:rustc-link-arg-bins={}", obj_path.display());
}

fn read_u16(bytes: &[u8], offset: usize) -> u16 {
    u16::from_le_bytes([bytes[offset], bytes[offset + 1]])
}

fn read_u32(bytes: &[u8], offset: usize) -> u32 {
    u32::from_le_bytes([
        bytes[offset],
        bytes[offset + 1],
        bytes[offset + 2],
        bytes[offset + 3],
    ])
}

fn parse_ico(ico: &[u8]) -> Vec<IconFrame<'_>> {
    assert!(ico.len() >= 6, "ICO file too short");
    let reserved = read_u16(ico, 0);
    let ico_type = read_u16(ico, 2);
    let count = usize::from(read_u16(ico, 4));
    assert!(
        reserved == 0 && ico_type == 1 && count > 0,
        "invalid ICO header (reserved={reserved}, type={ico_type}, count={count})"
    );
    let dir_end = 6 + count * 16;
    assert!(ico.len() >= dir_end, "truncated ICO directory");

    let mut frames = Vec::with_capacity(count);
    for i in 0..count {
        let base = 6 + i * 16;
        let width = ico[base];
        let height = ico[base + 1];
        let color_count = ico[base + 2];
        let reserved = ico[base + 3];
        let raw_planes = read_u16(ico, base + 4);
        let raw_bits = read_u16(ico, base + 6);
        let size = usize::try_from(read_u32(ico, base + 8)).expect("icon frame size fits usize");
        let offset =
            usize::try_from(read_u32(ico, base + 12)).expect("icon frame offset fits usize");
        let end = offset.checked_add(size).expect("icon frame range overflow");
        assert!(end <= ico.len(), "ICO frame {i} out of bounds");
        assert!(size > 0, "ICO frame {i} is empty");

        frames.push(IconFrame {
            width,
            height,
            color_count,
            reserved,
            planes: if raw_planes == 0 { 1 } else { raw_planes },
            bit_count: if raw_bits == 0 { 32 } else { raw_bits },
            data: &ico[offset..end],
        });
    }
    frames
}

fn build_group_icon_payload(frames: &[IconFrame<'_>]) -> Vec<u8> {
    let count = u16::try_from(frames.len()).expect("too many ICO frames");
    let mut out = Vec::with_capacity(6 + frames.len() * 14);
    out.extend_from_slice(&0u16.to_le_bytes()); // idReserved
    out.extend_from_slice(&1u16.to_le_bytes()); // idType = icon
    out.extend_from_slice(&count.to_le_bytes()); // idCount
    for (idx, frame) in frames.iter().enumerate() {
        let id = u16::try_from(idx + 1).expect("icon resource ID fits u16");
        let size = u32::try_from(frame.data.len()).expect("icon frame fits u32");
        out.push(frame.width);
        out.push(frame.height);
        out.push(frame.color_count);
        out.push(frame.reserved);
        out.extend_from_slice(&frame.planes.to_le_bytes());
        out.extend_from_slice(&frame.bit_count.to_le_bytes());
        out.extend_from_slice(&size.to_le_bytes());
        out.extend_from_slice(&id.to_le_bytes());
    }
    out
}

fn push_res_dir_header(buf: &mut Vec<u8>, id_entries: u16) {
    buf.extend_from_slice(&0u32.to_le_bytes()); // Characteristics
    buf.extend_from_slice(&0u32.to_le_bytes()); // TimeDateStamp
    buf.extend_from_slice(&0u16.to_le_bytes()); // MajorVersion
    buf.extend_from_slice(&0u16.to_le_bytes()); // MinorVersion
    buf.extend_from_slice(&0u16.to_le_bytes()); // NumberOfNamedEntries
    buf.extend_from_slice(&id_entries.to_le_bytes()); // NumberOfIdEntries
}

fn push_res_dir_entry(buf: &mut Vec<u8>, id: u32, offset: u32) {
    buf.extend_from_slice(&id.to_le_bytes());
    buf.extend_from_slice(&offset.to_le_bytes());
}

fn align4(len: usize) -> usize {
    (len + 3) & !3
}

fn build_icon_coff(ico: &[u8], arch: &str) -> Vec<u8> {
    let (machine, reloc_type) = match arch {
        "x86_64" => (IMAGE_FILE_MACHINE_AMD64, IMAGE_REL_AMD64_ADDR32NB),
        "aarch64" => (IMAGE_FILE_MACHINE_ARM64, IMAGE_REL_ARM64_ADDR32NB),
        "x86" => (IMAGE_FILE_MACHINE_I386, IMAGE_REL_I386_DIR32NB),
        other => panic!("unsupported Windows target architecture for icon resource: {other}"),
    };

    let frames = parse_ico(ico);
    let n = frames.len();
    let group_payload = build_group_icon_payload(&frames);

    // Precompute exact section-relative offsets inside `.rsrc`.
    let root_dir_size = 16 + 2 * 8;
    let icon_type_dir_off = root_dir_size;
    let icon_type_dir_size = 16 + n * 8;
    let group_type_dir_off = icon_type_dir_off + icon_type_dir_size;
    let group_type_dir_size = 16 + 8;

    let lang_dirs_start = group_type_dir_off + group_type_dir_size;
    let lang_dir_size = 16 + 8;
    let group_lang_dir_off = lang_dirs_start + n * lang_dir_size;

    let data_entries_start = group_lang_dir_off + lang_dir_size;
    let data_entry_size = 16;
    let group_data_entry_off = data_entries_start + n * data_entry_size;

    let payloads_start = align4(group_data_entry_off + data_entry_size);
    let mut icon_payload_offs = Vec::with_capacity(n);
    let mut cursor = payloads_start;
    for frame in &frames {
        icon_payload_offs.push(cursor);
        cursor = align4(cursor + frame.data.len());
    }
    let group_payload_off = cursor;
    let rsrc_total_len = align4(group_payload_off + group_payload.len());

    // Emit `.rsrc` section contents.
    let mut rsrc = Vec::with_capacity(rsrc_total_len);

    // Level 1: root directory (IDs sorted ascending: RT_ICON=3, RT_GROUP_ICON=14).
    push_res_dir_header(&mut rsrc, 2);
    push_res_dir_entry(
        &mut rsrc,
        RT_ICON,
        SUBDIR_FLAG | u32::try_from(icon_type_dir_off).unwrap(),
    );
    push_res_dir_entry(
        &mut rsrc,
        RT_GROUP_ICON,
        SUBDIR_FLAG | u32::try_from(group_type_dir_off).unwrap(),
    );

    // Level 2: RT_ICON directory (IDs 1..=N ascending).
    debug_assert_eq!(rsrc.len(), icon_type_dir_off);
    push_res_dir_header(&mut rsrc, u16::try_from(n).unwrap());
    for i in 0..n {
        let lang_off = lang_dirs_start + i * lang_dir_size;
        push_res_dir_entry(
            &mut rsrc,
            u32::try_from(i + 1).unwrap(),
            SUBDIR_FLAG | u32::try_from(lang_off).unwrap(),
        );
    }

    // Level 2: RT_GROUP_ICON directory (ID 1).
    debug_assert_eq!(rsrc.len(), group_type_dir_off);
    push_res_dir_header(&mut rsrc, 1);
    push_res_dir_entry(
        &mut rsrc,
        1,
        SUBDIR_FLAG | u32::try_from(group_lang_dir_off).unwrap(),
    );

    // Level 3: language directories (one per RT_ICON, then one for RT_GROUP_ICON).
    for i in 0..n {
        debug_assert_eq!(rsrc.len(), lang_dirs_start + i * lang_dir_size);
        let entry_off = data_entries_start + i * data_entry_size;
        push_res_dir_header(&mut rsrc, 1);
        push_res_dir_entry(&mut rsrc, LANG_EN_US, u32::try_from(entry_off).unwrap());
    }
    debug_assert_eq!(rsrc.len(), group_lang_dir_off);
    push_res_dir_header(&mut rsrc, 1);
    push_res_dir_entry(
        &mut rsrc,
        LANG_EN_US,
        u32::try_from(group_data_entry_off).unwrap(),
    );

    // Leaf IMAGE_RESOURCE_DATA_ENTRY records + ADDR32NB relocations on OffsetToData.
    let mut reloc_offsets = Vec::with_capacity(n + 1);
    for (i, frame) in frames.iter().enumerate() {
        let entry_off = rsrc.len();
        debug_assert_eq!(entry_off, data_entries_start + i * data_entry_size);
        reloc_offsets.push(u32::try_from(entry_off).unwrap());
        rsrc.extend_from_slice(&u32::try_from(icon_payload_offs[i]).unwrap().to_le_bytes());
        rsrc.extend_from_slice(&u32::try_from(frame.data.len()).unwrap().to_le_bytes());
        rsrc.extend_from_slice(&0u32.to_le_bytes()); // CodePage
        rsrc.extend_from_slice(&0u32.to_le_bytes()); // Reserved
    }
    debug_assert_eq!(rsrc.len(), group_data_entry_off);
    reloc_offsets.push(u32::try_from(group_data_entry_off).unwrap());
    rsrc.extend_from_slice(&u32::try_from(group_payload_off).unwrap().to_le_bytes());
    rsrc.extend_from_slice(&u32::try_from(group_payload.len()).unwrap().to_le_bytes());
    rsrc.extend_from_slice(&0u32.to_le_bytes()); // CodePage
    rsrc.extend_from_slice(&0u32.to_le_bytes()); // Reserved

    // Raw payloads, each 4-byte aligned.
    rsrc.resize(payloads_start, 0);
    for (i, frame) in frames.iter().enumerate() {
        debug_assert_eq!(rsrc.len(), icon_payload_offs[i]);
        rsrc.extend_from_slice(frame.data);
        rsrc.resize(align4(rsrc.len()), 0);
    }
    debug_assert_eq!(rsrc.len(), group_payload_off);
    rsrc.extend_from_slice(&group_payload);
    rsrc.resize(rsrc_total_len, 0);

    // Assemble COFF object file.
    let raw_data_off: u32 = 20 + 40;
    let rsrc_len_u32 = u32::try_from(rsrc.len()).expect("rsrc section fits u32");
    let reloc_count = u16::try_from(reloc_offsets.len()).expect("relocation count fits u16");
    let relocs_off = raw_data_off + rsrc_len_u32;
    let symtab_off = relocs_off + u32::from(reloc_count) * 10;

    // rustc links 32-bit MSVC programs with /SAFESEH, which rejects any object that
    // does not declare itself compatible. This one holds no code, so it can.
    let safe_seh = machine == IMAGE_FILE_MACHINE_I386;
    let symbol_count = if safe_seh { 3u32 } else { 2 }; // section + 1 aux, then @feat.00

    let mut coff = Vec::with_capacity(usize::try_from(symtab_off).unwrap() + 54 + 4);

    // IMAGE_FILE_HEADER (20 bytes)
    coff.extend_from_slice(&machine.to_le_bytes());
    coff.extend_from_slice(&1u16.to_le_bytes()); // NumberOfSections
    coff.extend_from_slice(&0u32.to_le_bytes()); // TimeDateStamp
    coff.extend_from_slice(&symtab_off.to_le_bytes()); // PointerToSymbolTable
    coff.extend_from_slice(&symbol_count.to_le_bytes()); // NumberOfSymbols
    coff.extend_from_slice(&0u16.to_le_bytes()); // SizeOfOptionalHeader
    coff.extend_from_slice(&0u16.to_le_bytes()); // Characteristics

    // IMAGE_SECTION_HEADER (40 bytes)
    coff.extend_from_slice(b".rsrc\0\0\0");
    coff.extend_from_slice(&0u32.to_le_bytes()); // VirtualSize
    coff.extend_from_slice(&0u32.to_le_bytes()); // VirtualAddress
    coff.extend_from_slice(&rsrc_len_u32.to_le_bytes()); // SizeOfRawData
    coff.extend_from_slice(&raw_data_off.to_le_bytes()); // PointerToRawData
    coff.extend_from_slice(&relocs_off.to_le_bytes()); // PointerToRelocations
    coff.extend_from_slice(&0u32.to_le_bytes()); // PointerToLinenumbers
    coff.extend_from_slice(&reloc_count.to_le_bytes()); // NumberOfRelocations
    coff.extend_from_slice(&0u16.to_le_bytes()); // NumberOfLinenumbers
    coff.extend_from_slice(&RSRC_CHARACTERISTICS.to_le_bytes());

    // `.rsrc` raw bytes
    coff.extend_from_slice(&rsrc);

    // Relocation entries (10 bytes each)
    for va in &reloc_offsets {
        coff.extend_from_slice(&va.to_le_bytes());
        coff.extend_from_slice(&0u32.to_le_bytes()); // SymbolTableIndex = .rsrc
        coff.extend_from_slice(&reloc_type.to_le_bytes());
    }

    // Symbol 0: `.rsrc` section symbol (18 bytes)
    coff.extend_from_slice(b".rsrc\0\0\0");
    coff.extend_from_slice(&0u32.to_le_bytes()); // Value
    coff.extend_from_slice(&1i16.to_le_bytes()); // SectionNumber (1-based)
    coff.extend_from_slice(&0u16.to_le_bytes()); // Type
    coff.push(IMAGE_SYM_CLASS_STATIC);
    coff.push(1); // NumberOfAuxSymbols

    // Symbol 1: Aux Format 5 section definition (18 bytes)
    coff.extend_from_slice(&rsrc_len_u32.to_le_bytes()); // Length
    coff.extend_from_slice(&reloc_count.to_le_bytes()); // NumberOfRelocations
    coff.extend_from_slice(&0u16.to_le_bytes()); // NumberOfLinenumbers
    coff.extend_from_slice(&0u32.to_le_bytes()); // CheckSum
    coff.extend_from_slice(&1i16.to_le_bytes()); // Number
    coff.push(0); // Selection
    coff.extend_from_slice(&[0u8; 3]); // Reserved

    // Symbol 2, x86 only: `@feat.00` with bit 0 set (SafeSEH compatible) (18 bytes)
    if safe_seh {
        coff.extend_from_slice(b"@feat.00");
        coff.extend_from_slice(&1u32.to_le_bytes()); // Value
        coff.extend_from_slice(&IMAGE_SYM_ABSOLUTE.to_le_bytes()); // SectionNumber
        coff.extend_from_slice(&0u16.to_le_bytes()); // Type
        coff.push(IMAGE_SYM_CLASS_STATIC);
        coff.push(0); // NumberOfAuxSymbols
    }

    // COFF string table header (4 bytes, empty table)
    coff.extend_from_slice(&4u32.to_le_bytes());

    coff
}
