//! The installer emits one safe typed failure document before it can reach live
//! owners when its declared or private inputs cannot be read.
use serde_json::Value;
use std::{path::PathBuf, process::Command};

struct Scratch(PathBuf);
impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[test]
fn missing_inputs_fail_each_read_only_verb_without_leaking_private_paths() {
    let scratch = Scratch(
        std::env::temp_dir().join(format!("installer-diagnostic-{}", uuid::Uuid::new_v4())),
    );
    std::fs::create_dir(&scratch.0).unwrap();
    let missing_repository = scratch.0.join("fixture-private-repository");
    let missing_private = scratch.0.join("fixture-private-operator-inputs");
    for action in ["plan", "doctor", "preflight"] {
        let output = Command::new(env!("CARGO_BIN_EXE_veoveo-installer"))
            .arg("--repository")
            .arg(&missing_repository)
            .arg("--private")
            .arg(&missing_private)
            .args(["--json", action])
            .stdin(std::process::Stdio::null())
            .output()
            .unwrap();
        assert_eq!(output.status.code(), Some(1));
        assert!(output.stderr.is_empty());
        let report: Value = serde_json::from_slice(&output.stdout).unwrap();
        assert_eq!(report["action"], action);
        assert_eq!(report["status"], 1);
        assert_eq!(report["outcome"], "failed");
        assert_eq!(report["checks"][0]["name"], "initialization");
        assert_eq!(report["checks"][0]["code"], "invalid_configuration");
        assert!(!report.to_string().contains("fixture-private"));
    }
}
