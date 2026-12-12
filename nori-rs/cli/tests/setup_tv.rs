use assert_cmd::Command;
use predicates::prelude::*;

#[test]
fn setup_tv_is_discoverable() {
    let assertion = Command::cargo_bin("nori")
        .unwrap()
        .arg("--help")
        .assert()
        .success();
    let help = std::str::from_utf8(&assertion.get_output().stdout).unwrap();
    let command = help
        .lines()
        .map(str::trim)
        .find(|line| line.starts_with("setup-tv "))
        .expect("top-level help lists setup-tv");
    insta::assert_snapshot!(command.split_once("  ").unwrap().1.trim(), @"Start guided TV setup in a new Nori cloud chat");

    Command::cargo_bin("nori")
        .unwrap()
        .args(["setup-tv", "--help"])
        .assert()
        .success()
        .stdout(predicate::str::contains("Usage: nori setup-tv"));
}

#[test]
fn setup_tv_rejects_positional_input() {
    Command::cargo_bin("nori")
        .unwrap()
        .args(["setup-tv", "unexpected"])
        .assert()
        .failure()
        .stderr(predicate::str::contains("unexpected argument"));
}

#[test]
fn setup_tv_rejects_piped_prompt_input() {
    Command::cargo_bin("nori")
        .unwrap()
        .args(["--stdin", "setup-tv"])
        .write_stdin("fixture-only")
        .assert()
        .failure()
        .stderr(predicate::str::contains(
            "Run `nori setup-tv` without prompt input",
        ));
}
