//! Regression test for the sparse `resources.arsc` encoding
//! (type-chunk flag 0x02: u16 offset array in 4-byte units + compact
//! 8-byte entries), discovered in Fase 1 on a real SDK overlay APK.
//! The committed sample APK uses the non-sparse encoding, so this
//! hand-assembled table is the CI coverage for the sparse path.
//! Layout mirrors the byte-verified structure (see docs/PROVENANCE.md).

fn put_u16(buf: &mut [u8], off: usize, v: u16) {
    buf[off..off + 2].copy_from_slice(&v.to_le_bytes());
}
fn put_u32(buf: &mut [u8], off: usize, v: u32) {
    buf[off..off + 4].copy_from_slice(&v.to_le_bytes());
}

fn utf8_pool(strings: &[&str]) -> Vec<u8> {
    let header = 28usize;
    let strings_start = header + 4 * strings.len();
    let mut data: Vec<u8> = Vec::new();
    let mut offsets: Vec<u32> = Vec::new();
    for s in strings {
        offsets.push(data.len() as u32);
        data.push(s.len() as u8);
        data.push(s.len() as u8);
        data.extend_from_slice(s.as_bytes());
        data.push(0);
    }
    let mut size = strings_start + data.len();
    while size % 4 != 0 {
        data.push(0);
        size += 1;
    }
    let mut buf = vec![0u8; size];
    put_u16(&mut buf, 0, 0x0001);
    put_u16(&mut buf, 2, 28);
    put_u32(&mut buf, 4, size as u32);
    put_u32(&mut buf, 8, strings.len() as u32);
    put_u32(&mut buf, 16, 0x100); // UTF-8 flag
    put_u32(&mut buf, 20, strings_start as u32);
    for (i, o) in offsets.iter().enumerate() {
        put_u32(&mut buf, header + 4 * i, *o);
    }
    buf[strings_start..strings_start + data.len()].copy_from_slice(&data);
    buf
}

fn utf16_pool(strings: &[&str]) -> Vec<u8> {
    let header = 28usize;
    let strings_start = header + 4 * strings.len();
    let mut data: Vec<u8> = Vec::new();
    let mut offsets: Vec<u32> = Vec::new();
    for s in strings {
        offsets.push(data.len() as u32);
        let units: Vec<u16> = s.encode_utf16().collect();
        data.extend_from_slice(&(units.len() as u16).to_le_bytes());
        for u in &units {
            data.extend_from_slice(&u.to_le_bytes());
        }
        data.extend_from_slice(&0u16.to_le_bytes());
    }
    let mut size = strings_start + data.len();
    while size % 4 != 0 {
        data.push(0);
        size += 1;
    }
    let mut buf = vec![0u8; size];
    put_u16(&mut buf, 0, 0x0001);
    put_u16(&mut buf, 2, 28);
    put_u32(&mut buf, 4, size as u32);
    put_u32(&mut buf, 8, strings.len() as u32);
    put_u32(&mut buf, 20, strings_start as u32);
    for (i, o) in offsets.iter().enumerate() {
        put_u32(&mut buf, header + 4 * i, *o);
    }
    buf[strings_start..strings_start + data.len()].copy_from_slice(&data);
    buf
}

/// Build a one-package arsc with a single sparse string type:
/// 0x7f020000 -> "app_name" = "hello", 0x7f020001 -> "icon" = "hello".
fn sparse_arsc() -> Vec<u8> {
    let global = utf8_pool(&["hello"]);
    let type_pool = utf16_pool(&["dummy", "string"]); // type id 2 -> index 1
    let key_pool = utf8_pool(&["app_name", "icon"]);

    // Sparse type chunk: header 84, u16 offsets [0, 2] at +84
    // (4-byte units), entriesStart 92, compact 8-byte entries.
    let mut type_chunk = vec![0u8; 108];
    put_u16(&mut type_chunk, 0, 0x0201);
    put_u16(&mut type_chunk, 2, 84);
    put_u32(&mut type_chunk, 4, 108);
    type_chunk[8] = 2; // type id
    type_chunk[9] = 2; // FLAG_SPARSE
    put_u32(&mut type_chunk, 12, 2); // entryCount
    put_u32(&mut type_chunk, 16, 92); // entriesStart
    put_u32(&mut type_chunk, 20, 64); // config size (default: rest zero)
    put_u16(&mut type_chunk, 84, 0);
    put_u16(&mut type_chunk, 86, 2);
    // entry 0 at +92: key 0, value size 8, type string, data 0
    put_u16(&mut type_chunk, 92, 0);
    type_chunk[94] = 8;
    type_chunk[95] = 0x03;
    put_u32(&mut type_chunk, 96, 0);
    // entry 1 at +100: key 1, value size 8, type string, data 0
    put_u16(&mut type_chunk, 100, 1);
    type_chunk[102] = 8;
    type_chunk[103] = 0x03;
    put_u32(&mut type_chunk, 104, 0);

    let pkg_header = 288usize;
    let pkg_size = pkg_header + type_pool.len() + key_pool.len() + type_chunk.len();
    let mut pkg = vec![0u8; pkg_size];
    put_u16(&mut pkg, 0, 0x0200);
    put_u16(&mut pkg, 2, pkg_header as u16);
    put_u32(&mut pkg, 4, pkg_size as u32);
    put_u32(&mut pkg, 8, 0x7f);
    put_u32(&mut pkg, 268, pkg_header as u32);
    put_u32(&mut pkg, 276, (pkg_header + type_pool.len()) as u32);
    pkg[pkg_header..pkg_header + type_pool.len()].copy_from_slice(&type_pool);
    let kp = pkg_header + type_pool.len();
    pkg[kp..kp + key_pool.len()].copy_from_slice(&key_pool);
    let tp = kp + key_pool.len();
    pkg[tp..tp + type_chunk.len()].copy_from_slice(&type_chunk);

    let total = 12 + global.len() + pkg.len();
    let mut buf = vec![0u8; total];
    put_u16(&mut buf, 0, 0x0002);
    put_u16(&mut buf, 2, 12);
    put_u32(&mut buf, 4, total as u32);
    put_u32(&mut buf, 8, 1);
    buf[12..12 + global.len()].copy_from_slice(&global);
    buf[12 + global.len()..].copy_from_slice(&pkg);
    buf
}

#[test]
fn sparse_type_chunk_lookup() {
    let bytes = sparse_arsc();
    let res = apk::arsc::parse(&bytes).expect("sparse arsc should parse");
    let e0 = res.lookup(0x7f02_0000).expect("entry 0");
    assert_eq!(e0.type_name, "string");
    assert_eq!(e0.key, "app_name");
    assert_eq!(e0.value, apk::axml::TypedValue::Str("hello".to_owned()));
    let e1 = res.lookup(0x7f02_0001).expect("entry 1");
    assert_eq!(e1.key, "icon");
    assert_eq!(e1.value, apk::axml::TypedValue::Str("hello".to_owned()));
    assert!(res.lookup(0x7f02_0002).is_none());
}
