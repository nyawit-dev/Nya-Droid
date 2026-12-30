//! Fase 1 tests against the committed sample APK (sources and rebuild
//! instructions in `examples/apk-sample/`). Expected values below are
//! exactly what `aapt dump badging sample.apk` prints for this fixture
//! (verified during Fase 1; see docs/PROVENANCE.md).

use std::path::PathBuf;

fn fixture() -> Vec<u8> {
    let path =
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../examples/apk-sample/sample.apk");
    std::fs::read(&path).unwrap_or_else(|e| panic!("cannot read {}: {e}", path.display()))
}

#[test]
fn inspect_matches_aapt_badging_data() {
    let bytes = fixture();
    let archive = apk::ApkArchive::parse(&bytes).expect("sample.apk should parse");
    let info = &archive.info;

    assert_eq!(info.package, "com.example.nyawithello");
    assert_eq!(info.version_code, Some(7));
    assert_eq!(info.version_name.as_deref(), Some("1.2.3"));
    assert_eq!(info.compile_sdk, Some(33));
    assert_eq!(info.min_sdk, Some(24));
    assert_eq!(info.target_sdk, Some(33));
    assert_eq!(
        info.permissions,
        [
            "android.permission.INTERNET",
            "android.permission.ACCESS_NETWORK_STATE"
        ]
    );
    assert_eq!(info.features.len(), 1);
    assert_eq!(info.features[0].name, "android.hardware.touchscreen");
    assert_eq!(info.application_label.as_deref(), Some("Nyawit Hello"));
    assert_eq!(
        info.application_icon.as_deref(),
        Some("res/drawable/ic_launcher.xml")
    );
    assert_eq!(
        info.launchable_activity.as_deref(),
        Some("com.example.nyawithello.MainActivity")
    );

    assert_eq!(info.activities.len(), 2);
    assert_eq!(
        info.activities[0].name,
        "com.example.nyawithello.MainActivity"
    );
    assert_eq!(info.activities[0].exported, Some(true));
    assert!(info.activities[0].launchable);
    assert_eq!(
        info.activities[1].name,
        "com.example.nyawithello.SettingsActivity"
    );
    assert_eq!(info.activities[1].exported, Some(false));
    assert_eq!(info.activities[1].label.as_deref(), Some("Settings"));
    assert!(!info.activities[1].launchable);

    assert_eq!(info.dex_files, ["classes.dex"]);
    assert_eq!(info.abis, ["arm64-v8a", "x86_64"]);
    assert_eq!(
        info.native_libraries,
        ["lib/arm64-v8a/libhello.so", "lib/x86_64/libhello.so"]
    );

    let text = info.format_inspect();
    assert!(text.contains("package: name='com.example.nyawithello' versionCode='7'"));
    assert!(text.contains("native-code: 'arm64-v8a' 'x86_64'"));
}

#[test]
fn axml_tree_exposes_resource_mapped_attributes() {
    let bytes = fixture();
    let archive = apk::ApkArchive::parse(&bytes).expect("parse");
    let root = &archive.manifest;
    assert_eq!(root.name, "manifest");

    let vc = root
        .android_attr("versionCode", &[0x0101_021b])
        .expect("versionCode attribute (verified id 0x0101021b via aapt xmltree)");
    assert_eq!(vc.resource_id, Some(0x0101_021b));
    assert_eq!(vc.value, apk::axml::TypedValue::Int(7));

    let uses_sdk = root.child("uses-sdk").expect("uses-sdk");
    assert_eq!(uses_sdk.attr_int("minSdkVersion", &[0x0101_020c]), Some(24));
    assert_eq!(
        uses_sdk.attr_int("targetSdkVersion", &[0x0101_0270]),
        Some(33)
    );
}

#[test]
fn resources_lookup_by_id() {
    let bytes = fixture();
    let archive = apk::ApkArchive::parse(&bytes).expect("parse");
    let res = archive.resources.as_ref().expect("resources.arsc parsed");

    let label = res.lookup(0x7f02_0000).expect("string/app_name");
    assert_eq!(label.type_name, "string");
    assert_eq!(label.key, "app_name");
    assert_eq!(
        label.value,
        apk::axml::TypedValue::Str("Nyawit Hello".to_owned())
    );

    let icon = res.lookup(0x7f01_0000).expect("drawable/ic_launcher");
    assert_eq!(icon.type_name, "drawable");
    assert_eq!(
        icon.value,
        apk::axml::TypedValue::Str("res/drawable/ic_launcher.xml".to_owned())
    );

    assert!(res.lookup(0x7f99_0000).is_none());
    assert!(res.lookup(0x0102_0000).is_none()); // framework package not in this table
}

#[test]
fn entries_and_entry_reading() {
    let bytes = fixture();
    let archive = apk::ApkArchive::parse(&bytes).expect("parse");
    let names: Vec<&str> = archive.entry_names().collect();
    for expected in [
        "AndroidManifest.xml",
        "resources.arsc",
        "classes.dex",
        "lib/x86_64/libhello.so",
    ] {
        assert!(
            names.contains(&expected),
            "missing entry {expected} in {names:?}"
        );
    }
    let dex = archive
        .read_entry("classes.dex")
        .expect("read dex")
        .expect("dex entry");
    assert_eq!(&dex[0..4], b"dex\n");
    assert!(archive
        .read_entry("nope.txt")
        .expect("read missing")
        .is_none());
}

#[test]
fn malformed_inputs_error_not_panic() {
    assert!(apk::ApkArchive::parse(&[]).is_err());
    assert!(apk::ApkArchive::parse(b"this is not a zip file").is_err());
    let bytes = fixture();
    assert!(apk::ApkArchive::parse(&bytes[..bytes.len() / 2]).is_err());
    assert!(apk::axml::parse(b"not xml at all").is_err());
    assert!(apk::arsc::parse(b"not arsc").is_err());
}
