use qyokala_client_tools::launcher::write_bridge_ini;
use std::fs;

#[test]
fn bridge_ini_writes_display_version_when_configured() {
    let dir = std::env::temp_dir().join("qyokala_bridge_ini_display_test");
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    let ini = dir.join("Qyokala.ClientBridge.ini");
    write_bridge_ini(&dir, 31280, "").unwrap();
    assert_eq!(
        fs::read_to_string(&ini).unwrap(),
        "[LocalServer]\r\nHttpPort=31280\r\n"
    );
    write_bridge_ini(&dir, 31299, " 1.0.1.26 ").unwrap();
    assert_eq!(
        fs::read_to_string(&ini).unwrap(),
        "[LocalServer]\r\nHttpPort=31299\r\nDisplayVersion=1.0.1.26\r\n"
    );
    assert!(write_bridge_ini(&dir, 31280, "bad;version").is_err());
    assert!(write_bridge_ini(&dir, 31280, &"x".repeat(65)).is_err());
    let _ = fs::remove_dir_all(&dir);
}
