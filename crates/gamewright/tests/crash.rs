#[test]
fn private_panic_report() {
    if std::env::var_os("GW_TEST_CRASH_CHILD").is_some() {
        assert!(gamewright::diagnostics::install_from_env("sample", "1").unwrap());
        panic!("private text");
    }
    let path = std::env::temp_dir().join(format!(
        "gw-report-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    let child = std::process::Command::new(std::env::current_exe().unwrap())
        .env("GW_TEST_CRASH_CHILD", "yes")
        .env("GW_CRASH_DIR", &path)
        .output()
        .unwrap();
    assert!(!child.status.success());
    let file = std::fs::read_dir(&path)
        .unwrap()
        .next()
        .unwrap()
        .unwrap()
        .path();
    let data = std::fs::read_to_string(&file).unwrap();
    assert!(!data.contains("private text"));
    let value: serde_json::Value = serde_json::from_str(&data).unwrap();
    assert_eq!(value["location"][0], "crash.rs");
    std::fs::remove_file(file).unwrap();
    std::fs::remove_dir(path).unwrap();
}
