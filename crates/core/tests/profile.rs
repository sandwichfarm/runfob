use runfob_core::*;

fn profile() -> Profile {
    Profile {
        schema: 1,
        generation: 1,
        id: uuid::Uuid::new_v4().to_string(),
        version: VERSION.into(),
        scope: Scope::Repository {
            owner: "an-org".into(),
            repo: "builds.v2_r".into(),
        },
        credential: Credential::Token {
            token: Secret::new("hidden1"),
        },
        wifi: Some(Wifi {
            ssid: "Café".into(),
            password: Secret::new("hidden password"),
        }),
        keyboard: "de".into(),
        labels: vec!["custom.v2".into(), "cpp++".into()],
        tools: TOOLS.map(str::to_string).to_vec(),
        delivery: Delivery::Download,
        settings: Settings {
            workers: 16,
            keep_history: true,
            ..Settings::default()
        },
        download_token: Some(Secret::new("hidden2")),
        history: vec![Run {
            slot: 2,
            steps: vec![Step::default()],
            samples: vec![
                Sample {
                    elapsed_secs: 2,
                    cpu_pct: Some(87.0),
                    ..Sample::default()
                },
                Sample {
                    elapsed_secs: 4,
                    ..Sample::default()
                },
            ],
            ..Run::default()
        }],
    }
}

#[test]
fn encrypted_record_payload_roundtrip() {
    let a = profile();
    let data = serde_json::to_value(&a).unwrap();
    let copy: Profile = serde_json::from_value(data.clone()).unwrap();
    copy.validate().unwrap();
    assert_eq!(serde_json::to_value(&copy).unwrap(), data);
    assert!(!format!("{copy:?}").contains("hidden"));
    let mut extra = data;
    extra["out_of_band"] = true.into();
    assert!(serde_json::from_value::<Profile>(extra).is_err());
    let control = Control::Apply {
        settings: a.settings,
    };
    assert_eq!(
        serde_json::from_str::<Control>(&serde_json::to_string(&control).unwrap()).unwrap(),
        control
    );
    assert!(
        serde_json::from_str::<Control>(
            r#"{"type":"apply","settings":{"workers":5},"command":"hello"}"#
        )
        .is_err()
    );
}

#[test]
fn scopes_are_path_segments() {
    for s in [
        "",
        "-org",
        "trailing-",
        "o/rg",
        "o%2frg",
        "x\r\nAccept-Language",
        "é",
        &"o".repeat(40),
    ] {
        assert!(
            Scope::Organization {
                org: s.into(),
                group_id: 1
            }
            .validate()
            .is_err()
        );
    }
    for s in [
        ".",
        "..",
        "../x",
        "",
        "a/b",
        "a?",
        "x#",
        "org\\repo",
        &"a".repeat(101),
    ] {
        assert!(
            Scope::Repository {
                owner: "owner".into(),
                repo: s.into()
            }
            .validate()
            .is_err()
        );
    }
    assert!(
        Scope::Organization {
            org: "owner".into(),
            group_id: 0
        }
        .validate()
        .is_err()
    );
    Scope::Organization {
        org: "a".repeat(39),
        group_id: 1,
    }
    .validate()
    .unwrap();
}

#[test]
fn malformed_credentials_never_echo_secrets() {
    for s in [
        "",
        "hidden !",
        "híd",
        "header\nAuthorization",
        &"a".repeat(1025),
    ] {
        let err = Credential::Token {
            token: Secret::new(s),
        }
        .validate()
        .unwrap_err()
        .to_string();
        assert!(!err.contains("hidden"));
    }
    let app = |client: &str, id, key: &str| Credential::App {
        client_id: client.into(),
        installation_id: id,
        private_key: Secret::new(key),
    };
    for kind in ["RSA PRIVATE KEY", "PRIVATE KEY"] {
        let pem = format!("-----BEGIN {kind}-----\nhidden\n-----END {kind}-----\n");
        app("Iv1.test", 1, &pem).validate().unwrap();
        assert!(app("", 1, &pem).validate().is_err());
        assert!(app("a", 0, &pem).validate().is_err());
    }
    for key in [
        "missing",
        "-----BEGIN PRIVATE KEY-----\n-----END PRIVATE KEY-----",
        &"X".repeat(32769),
    ] {
        assert!(app("app", 1, key).validate().is_err());
    }
}

#[test]
fn wifi_and_label_limits() {
    for name in ["", "x\0", &"é".repeat(17)] {
        assert!(
            Wifi {
                ssid: name.into(),
                password: Secret::new("test test")
            }
            .validate()
            .is_err()
        );
    }
    for p in ["a".repeat(8), " ".repeat(63), "A".repeat(64)] {
        Wifi {
            ssid: "é".repeat(16),
            password: Secret::new(p),
        }
        .validate()
        .unwrap();
    }
    for p in [
        "tiny",
        "abcdefgh\n",
        "abcdefghé",
        &"g".repeat(64),
        &"a".repeat(65),
    ] {
        assert!(
            Wifi {
                ssid: "wifi".into(),
                password: Secret::new(p)
            }
            .validate()
            .is_err()
        );
    }
    for label in [
        "Linux",
        "self-hosted",
        "X64",
        "runfob",
        "un safe",
        "x\n",
        "a,b",
        "",
        &"a".repeat(65),
    ] {
        assert!(validate_labels(&[label.into()]).is_err());
    }
    assert!(validate_labels(&["Custom".into(), "custom".into()]).is_err());
    assert!(validate_labels(&vec![String::new(); 33]).is_err());
    assert!(validate_tools(&["node".into(), "node".into()]).is_err());
    assert!(validate_tools(&["NODE".into()]).is_err());
    validate_labels(&[]).unwrap();
    validate_tools(&[]).unwrap();
    Settings::default().validate().unwrap();
}

#[test]
fn reject_tampered_profiles_and_malformed_history() {
    for change in [
        (|v: &mut Profile| v.schema = 2) as fn(&mut Profile),
        |v| v.generation = 0,
        |v| v.version.push('x'),
        |v| v.id = "bad".into(),
        |v| v.id = uuid::Uuid::nil().to_string(),
        |v| v.id = "00000000-0000-4000-0000-000000000000".into(),
        |v| v.id = uuid::Uuid::new_v4().simple().to_string(),
        |v| v.keyboard = "other".into(),
        |v| v.settings.workers = 17,
        |v| v.download_token = Some(Secret::new("hidden1")),
        |v| v.delivery = Delivery::Preload,
        |v| v.history = vec![Run::default(); MAX_RUNS + 1],
        |v| v.history[0].slot = 0,
        |v| v.history[0].samples.reverse(),
        |v| v.history[0].avg_cpu_pct = Some(f64::NAN),
        |v| v.history[0].steps[0].name = "\x1b[2J".into(),
        |v| v.history[0].steps = vec![Step::default(); MAX_STEPS + 1],
        |v| v.history[0].samples = vec![Sample::default(); MAX_SAMPLES + 1],
    ] {
        let mut v = profile();
        change(&mut v);
        assert!(v.validate().is_err());
    }
    assert_eq!(display_text("a\u{202e}b\t\n🍎", 4), "ab");
    assert_eq!(display_text("áb", 2), "á");
    let mut v = profile();
    v.delivery = Delivery::Preload;
    v.download_token = None;
    v.wifi = None;
    v.validate().unwrap();
}

#[test]
fn separate_release_secret_with_app() {
    let mut p = profile();
    p.credential = Credential::App {
        client_id: "Iv.123".into(),
        installation_id: 3,
        private_key: Secret::new("-----BEGIN PRIVATE KEY-----\nfixture\n-----END PRIVATE KEY-----"),
    };
    p.validate().unwrap();
}
