use pi_rpc::{LaunchOptions, remote_backend, set_extensions};
use std::path::PathBuf;

#[test]
fn only_local_launches_keep_the_desktop_dot_guard() {
    let files = ["gentle-ui.ts", "gentle-dot-persona.ts", "gentle-screen.ts"]
        .map(|name| PathBuf::from("extensions").join(name));
    set_extensions(files.to_vec());

    for launch in [
        ["wsl.exe", "-d", "Ubuntu", "--exec"],
        ["docker", "exec", "-i", "dev"],
    ] {
        let spec = remote_backend(&launch.map(str::to_owned), None, &[], |file| {
            assert_ne!(file, files[1], "desktop guard staged in {launch:?}");
            Some(format!("/cache/{}", file.file_name()?.to_str()?))
        })
        .unwrap();
        assert_eq!(
            &spec.args[launch.len() - 1..],
            [
                "env",
                "GENTLE_SHELL_INTERACTIVE_HOST=1",
                "gentle-shell",
                "--mode",
                "rpc",
                "--extension",
                "/cache/gentle-ui.ts",
                "--extension",
                "/cache/gentle-screen.ts",
            ]
        );
        assert_eq!(LaunchOptions::current().extensions, files);
    }
}
