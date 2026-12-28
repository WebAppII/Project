use super::super::*;

#[test]
fn startup_configuration_reads_the_process_environment() {
    // Arrange
    const CHILD: &str = "INVENTORY_CONFIG_TEST_CHILD";

    if std::env::var_os(CHILD).is_some() {
        let config = Config::from_env().expect("the child configuration should be valid");
        assert_eq!(config.database.url, DATABASE.1);
        assert_eq!(config.port, 18082);
        println!("environment_checked");
        return;
    }

    // Run only this test in a child with a controlled environment.
    let mut command = std::process::Command::new(std::env::current_exe().unwrap());
    command
        .arg("--nocapture")
        .arg("--exact")
        .arg("config::tests::integration::environment::startup_configuration_reads_the_process_environment")
        .env_clear()
        .env(CHILD, "1")
        .env(DATABASE.0, DATABASE.1)
        .env("PORT", "18082");

    // Preserve coverage reporting when the parent runs under instrumentation.
    if let Some(profile_file) = std::env::var_os("LLVM_PROFILE_FILE") {
        command.env("LLVM_PROFILE_FILE", profile_file);
    }

    let result = command
        .output()
        .expect("the configuration test should start");
    let stdout = String::from_utf8_lossy(&result.stdout);

    // Act
    let stderr = String::from_utf8_lossy(&result.stderr);

    // Assert
    assert!(
        result.status.success() && stdout.contains("environment_checked"),
        "Child test failed:\n{stdout}\n{stderr}"
    );
}
