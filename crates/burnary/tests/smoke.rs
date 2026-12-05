use std::process::Command;

#[test]
fn binary_prints_its_version() {
    let output = Command::new(env!("CARGO_BIN_EXE_burnary"))
        .output()
        .expect("burnary should run");

    assert!(output.status.success());
    assert_eq!(
        String::from_utf8_lossy(&output.stdout),
        format!("burnary {}\n", env!("CARGO_PKG_VERSION"))
    );
}
