use super::*;
use std::cell::Cell;

fn package() -> CodexRegisteredLaunch {
    CodexRegisteredLaunch {
        family_name: "OpenAI.Codex_pub".into(),
        app_id: "Gui".into(),
        executable: r"C:\WindowsApps\OpenAI.Codex_1_x64__pub\app\ChatGPT.exe".into(),
    }
}

#[test]
fn plain_store_default_uses_explorer_and_the_registered_gui_application_id() {
    let system_root = Path::new(r"D:\Windows");
    let args = ["  ".to_owned()];
    let command = codex_default_store_shell_command(system_root, &package(), None, &args, false)
        .expect("plain default can use the registered Store entry");
    assert_eq!(
        Path::new(command.get_program()),
        system_root.join("explorer.exe")
    );
    assert_eq!(
        command.get_args().collect::<Vec<_>>(),
        [std::ffi::OsStr::new(r"shell:AppsFolder\OpenAI.Codex_pub!Gui")]
    );
}

#[test]
fn store_default_preserves_custom_home_proxy_environment_and_arguments() {
    let root = Path::new(r"C:\Windows");
    let package = package();
    assert!(
        codex_default_store_shell_command(root, &package, Some(r"D:\Profile"), &[], false)
            .is_none()
    );
    assert!(codex_default_store_shell_command(root, &package, None, &[], true).is_none());
    let args = ["--remote-debugging-port=9222".to_owned()];
    assert!(codex_default_store_shell_command(root, &package, None, &args, false).is_none());
}

#[test]
fn configured_path_success_never_runs_automatic_discovery() {
    let selected = PathBuf::from(r"D:\Custom\ChatGPT.exe");
    let result = launch_codex_default_with_path_fallback(
        Some(selected.clone()),
        || panic!("A configured client must be attempted before any discovery"),
        |path| {
            assert_eq!(path, selected);
            Ok((123, path.to_path_buf()))
        },
    )
    .unwrap();
    assert_eq!(result, (123, selected));
}

#[test]
fn failed_configured_path_discovers_once_skips_duplicates_and_tries_later_entries() {
    let discovery_count = Cell::new(0);
    let mut attempted = Vec::new();
    let result = launch_codex_default_with_path_fallback(
        Some(PathBuf::from(r"D:\Custom\ChatGPT.exe")),
        || {
            assert_eq!(discovery_count.replace(1), 0);
            [
                "d:/custom/chatgpt.EXE",
                r"E:\Broken\ChatGPT.exe",
                r"E:\Broken\ChatGPT.exe",
                r"E:\Current\ChatGPT.exe",
            ]
            .map(PathBuf::from)
            .to_vec()
        },
        |path| {
            attempted.push(path.to_path_buf());
            if path == Path::new(r"E:\Current\ChatGPT.exe") {
                Ok((456, path.to_path_buf()))
            } else {
                Err(CodexDefaultLaunchFailure::NotStarted("not usable".into()))
            }
        },
    )
    .unwrap();
    assert_eq!(discovery_count.get(), 1);
    assert_eq!(attempted.len(), 3);
    assert_eq!(attempted[0], Path::new(r"D:\Custom\ChatGPT.exe"));
    assert_eq!(result, (456, PathBuf::from(r"E:\Current\ChatGPT.exe")));
}

#[test]
fn missing_configuration_uses_discovered_path_and_preserves_refreshed_launch_target() {
    let result = launch_codex_default_with_path_fallback(
        None,
        || vec![PathBuf::from(r"E:\Old\ChatGPT.exe")],
        |_| Ok((789, PathBuf::from(r"E:\New\ChatGPT.exe"))),
    )
    .unwrap();
    assert_eq!(result, (789, PathBuf::from(r"E:\New\ChatGPT.exe")));
}

#[test]
fn configured_dispatch_or_confirmation_failure_never_discovers_another_entry() {
    for error in ["activation failed", "confirmation timed out"] {
        let result = launch_codex_default_with_path_fallback(
            Some(PathBuf::from(r"D:\Custom\ChatGPT.exe")),
            || panic!("Do not risk launching a second client after dispatch"),
            |_| Err(CodexDefaultLaunchFailure::Dispatched(error.into())),
        );
        assert_eq!(result.unwrap_err(), error);
    }
}

#[test]
fn discovered_dispatch_failure_stops_before_trying_later_candidates() {
    let attempts = Cell::new(0);
    let result = launch_codex_default_with_path_fallback(
        None,
        || vec![PathBuf::from("first"), PathBuf::from("second")],
        |_| {
            attempts.set(attempts.get() + 1);
            Err(CodexDefaultLaunchFailure::Dispatched("uncertain".into()))
        },
    );
    assert_eq!(result.unwrap_err(), "uncertain");
    assert_eq!(attempts.get(), 1);
}

#[test]
fn exhausted_candidates_report_original_failures_without_claiming_success() {
    let result = launch_codex_default_with_path_fallback(
        Some(PathBuf::from("configured")),
        || vec![PathBuf::from("detected")],
        |path| {
            Err(CodexDefaultLaunchFailure::NotStarted(format!(
                "rejected {}",
                path.display()
            )))
        },
    );
    let error = result.unwrap_err();
    assert!(error.contains("rejected configured"));
    assert!(error.contains("rejected detected"));
    assert!(
        launch_codex_default_with_path_fallback(None, Vec::new, |_| panic!("No available entry"),)
            .is_err()
    );
}

#[test]
fn missing_paths_keep_the_error_protocol_used_by_the_path_configuration_dialog() {
    let error = launch_codex_default_with_path_fallback(
        Some(PathBuf::from(r"D:\Missing\ChatGPT.exe")),
        Vec::new,
        |_| {
            Err(CodexDefaultLaunchFailure::NotStarted(
                app_path_missing_error("codex"),
            ))
        },
    )
    .unwrap_err();
    assert_eq!(error, "APP_PATH_NOT_FOUND:codex");
}

#[test]
fn stale_registration_can_fall_back_only_when_no_client_was_created() {
    let activated = Cell::new(0);
    let result = activate_codex_default_package_with_refresh(
        package(),
        |_| {
            activated.set(activated.get() + 1);
            Err("CODEX_PACKAGE_REGISTRATION_CHANGED: entry rejected".into())
        },
        || Ok(package()),
    );
    assert!(matches!(
        result,
        Err(CodexDefaultLaunchFailure::NotStarted(_))
    ));
    assert_eq!(activated.get(), 2);

    let result = activate_codex_default_package_with_refresh(
        package(),
        |_| Err("CODEX_PACKAGE_REGISTRATION_CHANGED: entry rejected".into()),
        || Err("registration query failed".into()),
    );
    assert!(
        matches!(result, Err(CodexDefaultLaunchFailure::NotStarted(error)) if error == "registration query failed")
    );
}

#[test]
fn confirmed_package_creation_denial_tries_the_next_available_entry() {
    use codex_package_launcher::LaunchReply;
    let selected = PathBuf::from(r"C:\WindowsApps\First\ChatGPT.exe");
    let next = PathBuf::from(r"D:\WindowsApps\Second\ChatGPT.exe");
    let result = launch_codex_default_with_path_fallback(
        Some(selected.clone()),
        || vec![selected.clone(), next.clone()],
        |path| {
            if path == selected {
                activate_codex_default_package_with_refresh(
                    package(),
                    |_| resolve_codex_package_activation_reply(
                        Some(LaunchReply::Failed {
                            message: "Client process creation failed: Access is denied. (os error 5)".into(),
                        }),
                        Ok(String::new()),
                    ).map(|_| ()),
                    || panic!("Access denied does not require a registration refresh"),
                )?;
                panic!("The first client did not start");
            }
            assert_eq!(path, next);
            Ok((456, path.to_path_buf()))
        },
    );
    assert_eq!(result.unwrap(), (456, next));
}

#[test]
fn uncertain_package_execution_does_not_retry_a_stale_marker_in_diagnostics() {
    let result = activate_codex_default_package_with_refresh(
        package(),
        |_| resolve_codex_package_activation_reply(
            None,
            Err("launch probe mentions CODEX_PACKAGE_REGISTRATION_CHANGED inside its report".into()),
        ).map(|_| ()),
        || panic!("An error detail does not prove that no client was dispatched"),
    );
    assert!(result.is_ok());
}

#[test]
fn ambiguous_activation_continues_to_confirmation_without_refresh_or_relaunch() {
    let activated = Cell::new(0);
    let result = activate_codex_default_package_with_refresh(
        package(),
        |_| {
            activated.set(activated.get() + 1);
            Err("CODEX_ACTIVATION_UNCERTAIN: no receipt".into())
        },
        || panic!("An uncertain dispatch must only confirm the process"),
    );
    assert!(result.is_ok());
    assert_eq!(activated.get(), 1);
    let result = activate_codex_default_package_with_refresh(
        package(),
        |_| Err("PowerShell failed without a receipt".into()),
        || panic!("Unknown failures must not refresh and relaunch"),
    );
    assert!(matches!(
        result,
        Err(CodexDefaultLaunchFailure::Dispatched(_))
    ));
}

#[test]
fn discovery_reads_actual_gui_id_and_rejects_runner_traversal_and_ambiguity() {
    let manifest = r#"<Package><Applications>
      <Application Id="Runner" Executable="app/resources/codex.exe" />
      <Application Id="DesktopGui" Executable="desktop/ChatGPT.exe" />
    </Applications></Package>"#;
    assert_eq!(
        appx_manifest_gui_executable_from_text(manifest).as_deref(),
        Some("desktop/ChatGPT.exe")
    );
    for invalid in [
        r#"<Application Id="Gui" Executable="../ChatGPT.exe" />"#,
        r#"<Application Id="Gui" Executable="C:/ChatGPT.exe" />"#,
        r#"<Application Id="Gui" Executable="/app/ChatGPT.exe" />"#,
        r#"<Application Id="" Executable="app/ChatGPT.exe" />"#,
        r#"<Application Id="Runner" Executable="app/resources/codex.exe" />"#,
        r#"<Applications><Application Id="One" Executable="one/ChatGPT.exe" /><Application Id="Two" Executable="two/ChatGPT.exe" /></Applications>"#,
    ] {
        assert_eq!(
            appx_manifest_gui_executable_from_text(invalid),
            None,
            "{invalid}"
        );
    }
}

#[test]
#[cfg(target_os = "windows")]
fn windows_default_uses_system_singleton_and_ignores_skydive() {
    assert_eq!(resolve_codex_default_account_app_user_data_dir(Some("acct-a")), None);
    assert!(is_codex_windows_main_process_command_line("ChatGPT.exe type=click&tag=123"));
    assert!(!is_codex_windows_main_process_command_line("ChatGPT.exe --open-skydive"));
    assert!(!is_codex_windows_main_process_command_line("ChatGPT.exe --OPEN-SKYDIVE=true"));
    assert!(!is_codex_windows_main_process_command_line("ChatGPT.exe --type=utility"));
    assert!(build_codex_windows_profile_args(&["--user-data-dir=old".into()], None)
        .iter().all(|arg| !arg.starts_with("--user-data-dir")));
}

#[test]
fn legacy_account_profiles_still_match_default_process() {
    let _lock = crate::modules::test_support::env_lock()
        .lock()
        .unwrap_or_else(|err| err.into_inner());
    let temp = tempfile::tempdir().expect("temp data dir");
    let previous = std::env::var_os("COCKPIT_TOOLS_TEST_DATA_DIR");
    std::env::set_var("COCKPIT_TOOLS_TEST_DATA_DIR", temp.path());

    let dir_a = crate::modules::codex_instance::get_default_account_app_user_data_dir("acct-a")
        .expect("dir a");
    let dir_b = crate::modules::codex_instance::get_default_account_app_user_data_dir("acct-b")
        .expect("dir b");
    assert_ne!(dir_a, dir_b);
    assert!(crate::modules::codex_instance::is_default_account_app_user_data_dir(&dir_a));
    assert!(!crate::modules::codex_instance::is_default_account_app_user_data_dir(
        &temp.path().join("instances").join("codex-app-data").join("managed-1")
    ));
    assert!(is_codex_windows_default_process_dir(
        dir_a.to_str(),
        &HashSet::new()
    ));
    assert!(codex_proxy_profile_matches(dir_a.to_str(), None));
    assert_eq!(
        crate::modules::codex_instance::resolve_default_account_profile_key(Some(
            crate::modules::codex_instance::CODEX_API_SERVICE_BIND_ACCOUNT_ID
        )),
        None
    );

    let mut cmd = Command::new("codex.exe");
    prepare_codex_windows_default_command_with_profile(
        &mut cmd,
        &["--remote-debugging-port=9222".to_string()],
        None,
        Some(&dir_a),
    );
    let args: Vec<String> = cmd
        .get_args()
        .map(|value| value.to_string_lossy().into_owned())
        .collect();
    assert!(args.contains(&format!("--user-data-dir={}", dir_a.to_string_lossy())));
    let envs: std::collections::HashMap<String, Option<String>> = cmd
        .get_envs()
        .map(|(k, v)| {
            (
                k.to_string_lossy().into_owned(),
                v.map(|val| val.to_string_lossy().into_owned()),
            )
        })
        .collect();
    assert_eq!(
        envs.get("CODEX_ELECTRON_USER_DATA_PATH").and_then(|v| v.as_deref()),
        Some(dir_a.to_string_lossy().as_ref())
    );
    assert_eq!(envs.get("CODEX_HOME"), Some(&None));

    match previous {
        Some(value) => std::env::set_var("COCKPIT_TOOLS_TEST_DATA_DIR", value),
        None => std::env::remove_var("COCKPIT_TOOLS_TEST_DATA_DIR"),
    }
}
