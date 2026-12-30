use std::rc::Rc;
use vm::{Value, Vm};

#[test]
fn native_jni_bridge_register_and_call() {
    let app = dex::DexFile::parse(include_bytes!("../../../examples/fase5/app.dex")).unwrap();
    let framework =
        dex::DexFile::parse(include_bytes!("../../../framework/framework.dex")).unwrap();
    let mut vm = Vm::new_with_dexes(vec![framework, app], Vec::<u8>::new());
    vm.register_native(
        "LNativeApp;",
        "add",
        "(II)I",
        Rc::new(|args: &[Value]| {
            let a = match args.first() {
                Some(Value::Int(v)) => *v,
                _ => 0,
            };
            let b = match args.get(1) {
                Some(Value::Int(v)) => *v,
                _ => 0,
            };
            Ok(Some(Value::Int(a + b)))
        }),
    );
    vm.run_main("LNativeApp;").unwrap();
    assert!(vm.loaded_libraries.iter().any(|n| n == "demo"));
    let out = String::from_utf8(vm.into_writer()).unwrap();
    assert_eq!(out.trim(), "native=42");
}

#[cfg(target_arch = "x86_64")]
#[test]
fn dex_calls_real_elf64_native_so_end_to_end() {
    // Build a minimal SysV64 ELF64 .so exporting `Java_NativeApp_add`
    // (`lea eax, [rdx + rcx]; ret`) and `JNI_OnLoad` returning JNI_VERSION_1_6.
    let mut so = vec![0u8; 0x2000];
    let code_off = 0x1000usize;
    // 0x1000: Java_NativeApp_add(rdi=env, rsi=cls, edx=a, ecx=b) -> eax = a + b
    so[code_off..code_off + 4].copy_from_slice(&[0x8d, 0x04, 0x0a, 0xc3]);
    // 0x1010: JNI_OnLoad -> return JNI_VERSION_1_6 (0x00010006)
    so[code_off + 0x10..code_off + 0x16].copy_from_slice(&[0xb8, 0x06, 0x00, 0x01, 0x00, 0xc3]);

    let dynstr_off = 0x1200usize;
    let mut dynstr = Vec::new();
    let add_str = |buf: &mut Vec<u8>, s: &str| -> u32 {
        let off = buf.len() as u32;
        buf.extend_from_slice(s.as_bytes());
        buf.push(0);
        off
    };
    let _ = add_str(&mut dynstr, "");
    let s_add = add_str(&mut dynstr, "Java_NativeApp_add");
    let s_onload = add_str(&mut dynstr, "JNI_OnLoad");
    so[dynstr_off..dynstr_off + dynstr.len()].copy_from_slice(&dynstr);

    let dynsym_off = 0x1300usize;
    let write_sym = |buf: &mut [u8], idx: usize, name: u32, val: u64| {
        let o = dynsym_off + idx * 24;
        buf[o..o + 4].copy_from_slice(&name.to_le_bytes());
        buf[o + 4] = 0x12; // STB_GLOBAL | STT_FUNC
        buf[o + 6..o + 8].copy_from_slice(&1u16.to_le_bytes());
        buf[o + 8..o + 16].copy_from_slice(&val.to_le_bytes());
    };
    write_sym(&mut so, 1, s_add, 0x1000);
    write_sym(&mut so, 2, s_onload, 0x1010);

    let shstr_off = 0x1400usize;
    let mut shstr = Vec::new();
    let _ = add_str(&mut shstr, "");
    let n_text = add_str(&mut shstr, ".text");
    let n_dynstr = add_str(&mut shstr, ".dynstr");
    let n_dynsym = add_str(&mut shstr, ".dynsym");
    let n_shstr = add_str(&mut shstr, ".shstrtab");
    so[shstr_off..shstr_off + shstr.len()].copy_from_slice(&shstr);

    let phoff = 64u64;
    let shoff = 0x1500u64;
    so[0..4].copy_from_slice(b"\x7fELF");
    so[4] = 2;
    so[5] = 1;
    so[6] = 1;
    so[16..18].copy_from_slice(&3u16.to_le_bytes());
    so[18..20].copy_from_slice(&62u16.to_le_bytes());
    so[20..24].copy_from_slice(&1u32.to_le_bytes());
    so[32..40].copy_from_slice(&phoff.to_le_bytes());
    so[40..48].copy_from_slice(&shoff.to_le_bytes());
    so[52..54].copy_from_slice(&64u16.to_le_bytes());
    so[54..56].copy_from_slice(&56u16.to_le_bytes());
    so[56..58].copy_from_slice(&1u16.to_le_bytes());
    so[58..60].copy_from_slice(&64u16.to_le_bytes());
    so[60..62].copy_from_slice(&5u16.to_le_bytes());
    so[62..64].copy_from_slice(&4u16.to_le_bytes());

    let ph = phoff as usize;
    so[ph..ph + 4].copy_from_slice(&1u32.to_le_bytes()); // PT_LOAD
    so[ph + 4..ph + 8].copy_from_slice(&5u32.to_le_bytes()); // PF_R | PF_X
    so[ph + 8..ph + 16].copy_from_slice(&0x1000u64.to_le_bytes());
    so[ph + 16..ph + 24].copy_from_slice(&0x1000u64.to_le_bytes());
    so[ph + 24..ph + 32].copy_from_slice(&0x1000u64.to_le_bytes());
    so[ph + 32..ph + 40].copy_from_slice(&0x100u64.to_le_bytes());
    so[ph + 40..ph + 48].copy_from_slice(&0x100u64.to_le_bytes());
    so[ph + 48..ph + 56].copy_from_slice(&0x1000u64.to_le_bytes());

    let write_sh = |buf: &mut [u8],
                    idx: usize,
                    name: u32,
                    shtype: u32,
                    off: u64,
                    sz: u64,
                    link: u32,
                    entsize: u64| {
        let o = shoff as usize + idx * 64;
        buf[o..o + 4].copy_from_slice(&name.to_le_bytes());
        buf[o + 4..o + 8].copy_from_slice(&shtype.to_le_bytes());
        buf[o + 24..o + 32].copy_from_slice(&off.to_le_bytes());
        buf[o + 32..o + 40].copy_from_slice(&sz.to_le_bytes());
        buf[o + 40..o + 44].copy_from_slice(&link.to_le_bytes());
        buf[o + 56..o + 64].copy_from_slice(&entsize.to_le_bytes());
    };
    write_sh(&mut so, 1, n_text, 1, 0x1000, 0x100, 0, 0);
    write_sh(
        &mut so,
        2,
        n_dynstr,
        3,
        dynstr_off as u64,
        dynstr.len() as u64,
        0,
        0,
    );
    write_sh(&mut so, 3, n_dynsym, 11, dynsym_off as u64, 3 * 24, 2, 24);
    write_sh(
        &mut so,
        4,
        n_shstr,
        3,
        shstr_off as u64,
        shstr.len() as u64,
        0,
        0,
    );

    let app = dex::DexFile::parse(include_bytes!("../../../examples/fase5/app.dex")).unwrap();
    let framework =
        dex::DexFile::parse(include_bytes!("../../../framework/framework.dex")).unwrap();
    let mut vm = Vm::new_with_dexes(vec![framework, app], Vec::<u8>::new());
    let loaded = ndk::loader::load_named_libs(&[("demo".to_string(), so)], 0x7000_0000).unwrap();
    let (name, image, _report) = loaded.into_iter().next().unwrap();
    vm.native_executor_mut().add_image(name, image);

    // No Rust handler registered: DEX `NativeApp.add(20, 22)` executes the real
    // SysV64 machine code from the loaded ELF64 `.so` via JNI!
    vm.run_main("LNativeApp;").unwrap();
    let out = String::from_utf8(vm.into_writer()).unwrap();
    assert_eq!(out.trim(), "native=42");
}
