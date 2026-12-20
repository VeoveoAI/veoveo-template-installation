//! The repository this installer lives in: its declaration parses, names only files that
//! exist, and its lock decodes with core's installation contract.

use std::path::Path;

use veoveo_installer::{declaration::Declaration, inputs::read_lock};

fn repository() -> &'static Path {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .expect("the installer is a directory of its repository")
}

#[test]
fn the_mounted_veoveo_binary_has_computer_hub_and_lore_access() {
    use veoveo_installer::{
        declaration::StepKind,
        openshell::{declared_policy, declared_profile},
    };

    const VEOVEO: &str = "/opt/veoveo/hub-sdk-cli/usr/local/bin/veoveo";
    const LORE: &str = "/opt/veoveo/lore/usr/local/bin/lore";
    let read = |file: &str| std::fs::read_to_string(repository().join(file)).unwrap();
    let computer = declared_policy(&read("kubernetes/policies/computer-v1.yaml")).unwrap();
    let hub = &computer["network_policies"]["hub"];
    assert!(
        hub["binaries"]
            .as_array()
            .unwrap()
            .iter()
            .any(|binary| binary["path"] == VEOVEO)
    );
    assert_eq!(hub["endpoints"][0]["path"], "/mcp/computer");
    assert_eq!(
        hub["endpoints"][0]["credential_binding"]["provider"],
        "computer-hub"
    );

    let identity = &computer["network_policies"]["lore_identity"];
    assert_eq!(identity["binaries"], serde_json::json!([{"path": VEOVEO}]));
    let endpoints = identity["endpoints"].as_array().unwrap();
    let expected = [
        ("GET", "/oauth/.well-known/openid-configuration"),
        ("POST", "/oauth/device_authorization"),
        ("POST", "/oauth/token"),
        ("POST", "/oauth/revoke"),
        ("GET", "/oauth/jwks.json"),
    ];
    assert_eq!(endpoints.len(), expected.len());
    for (method, path) in expected {
        let endpoint = endpoints
            .iter()
            .find(|endpoint| endpoint["path"] == path)
            .unwrap();
        assert_eq!(endpoint["host"], hub["endpoints"][0]["host"]);
        assert_eq!(endpoint["port"], 443);
        assert_eq!(endpoint["protocol"], "rest");
        assert_eq!(endpoint["enforcement"], "enforce");
        assert!(endpoint["credential_binding"].is_null());
        assert_eq!(
            endpoint["rules"],
            serde_json::json!([{"allow": {"method": method, "path": path}}])
        );
    }

    let lore = declared_profile(&read("openshell/providers/lore.yaml")).unwrap();
    assert_eq!(lore["id"], "vv-lore");
    assert_eq!(
        lore["credentials"][0]["env_vars"],
        serde_json::json!(["LORE_ACCESS_TOKEN"])
    );
    let binaries = lore["binaries"].as_array().unwrap();
    assert_eq!(binaries.len(), 2);
    assert!(
        binaries
            .iter()
            .any(|binary| binary.as_str() == Some(VEOVEO))
    );
    assert!(binaries.iter().any(|binary| binary.as_str() == Some(LORE)));

    let declaration = Declaration::read(repository()).unwrap();
    let template = declaration
        .steps
        .iter()
        .find_map(|step| match &step.kind {
            StepKind::Templates(templates) => templates
                .iter()
                .find(|template| template.name == "computer-v1"),
            _ => None,
        })
        .unwrap();
    assert_eq!(template.image.as_deref(), Some("computer"));
    assert_eq!(template.environment["VEOVEO_CLI_PROFILE"], "computer");
    assert_eq!(
        template.environment["VEOVEO_CLI_BEARER_ENV"],
        "COMPUTER_HUB_REFERENCE"
    );
    assert_eq!(
        template.environment["VEOVEO_CLI_HUB"],
        format!("https://{}", hub["endpoints"][0]["host"].as_str().unwrap())
    );
    assert_eq!(
        template.environment["VEOVEO_LORE_REMOTE"],
        format!(
            "grpcs://{}:{}",
            lore["endpoints"][0]["host"].as_str().unwrap(),
            lore["endpoints"][0]["port"].as_u64().unwrap()
        )
    );
    let driver: serde_json::Value = serde_json::from_str(&read(
        template.driver_config.as_ref().unwrap().to_str().unwrap(),
    ))
    .unwrap();
    let driver = &driver["kubernetes"];
    assert!(
        driver["volumes"]
            .as_array()
            .unwrap()
            .iter()
            .any(|volume| volume["name"] == "hub-sdk-cli"
                && volume["image"]["reference"] == "@image:hub-sdk-cli@")
    );
    assert!(
        driver["containers"]["agent"]["volume_mounts"]
            .as_array()
            .unwrap()
            .iter()
            .any(|mount| mount["name"] == "hub-sdk-cli"
                && mount["mount_path"] == "/opt/veoveo/hub-sdk-cli"
                && mount["read_only"] == true)
    );

    let factory = declared_profile(&read("openshell/providers/factory-lore.yaml")).unwrap();
    assert!(
        factory["binaries"]
            .as_array()
            .unwrap()
            .iter()
            .all(|binary| binary.as_str() != Some(VEOVEO))
    );
}

#[test]
fn media_can_call_only_its_declared_embedding_and_artifact_tools_on_both_profiles() {
    use veoveo_installer::openshell::declared_policy;

    let declaration = Declaration::read(repository()).unwrap();
    let media = declaration
        .sandboxes()
        .find(|sandbox| sandbox.registers.as_deref() == Some("media"))
        .expect("the installation declares Media");
    assert_eq!(media.policy, Path::new("kubernetes/policies/media.yaml"));
    let text = std::fs::read_to_string(repository().join(&media.policy)).unwrap();
    let policy = declared_policy(&text).unwrap();
    let networks = policy["network_policies"].as_object().unwrap();
    let delegated = &networks["delegated_calls"];
    assert_eq!(
        delegated["binaries"],
        serde_json::json!([{"path": "/usr/local/bin/veoveo-mcp-media"}])
    );
    let mut profiles = Vec::new();
    for (name, network) in networks {
        for endpoint in network["endpoints"].as_array().unwrap() {
            if endpoint["protocol"] == "mcp" {
                assert_eq!(name, "delegated_calls");
                profiles.push(endpoint["path"].as_str().unwrap());
            }
        }
    }
    profiles.sort_unstable();
    assert_eq!(profiles, ["/mcp/computer", "/mcp/local"]);

    let mut expected = vec![
        ("server/discover", None),
        ("ping", None),
        ("tools/list", None),
        ("tools/call", Some("artifact__create_upload")),
        ("tools/call", Some("artifact__sign_upload_parts")),
        ("tools/call", Some("artifact__complete_upload")),
        ("tools/call", Some("artifact__abort_upload")),
        ("tools/call", Some("embedding__embed")),
        ("resources/read", None),
        ("subscriptions/listen", None),
    ];
    expected.sort_unstable();
    let endpoints = delegated["endpoints"].as_array().unwrap();
    assert_eq!(endpoints.len(), 2);
    for endpoint in endpoints {
        assert_eq!(endpoint["port"], 443);
        assert_eq!(
            format!("https://{}", endpoint["host"].as_str().unwrap()),
            media.environment["VEOVEO_HUB_ISSUER"]
        );
        assert_eq!(endpoint["protocol"], "mcp");
        assert_eq!(endpoint["enforcement"], "enforce");
        assert!(endpoint["credential_binding"].is_null());
        assert_eq!(
            endpoint["mcp"]["versions"],
            serde_json::json!(["2026-07-28"])
        );
        assert_ne!(endpoint["mcp"]["allow_all_known_mcp_methods"], true);
        let mut allowed = endpoint["rules"]
            .as_array()
            .unwrap()
            .iter()
            .map(|rule| {
                let allow = &rule["allow"];
                (allow["method"].as_str().unwrap(), allow["tool"].as_str())
            })
            .collect::<Vec<_>>();
        allowed.sort_unstable();
        assert_eq!(allowed, expected);
    }
}

#[test]
fn the_declaration_names_files_that_exist() {
    let declaration = Declaration::read(repository()).unwrap();
    assert!(!declaration.steps.is_empty());
    let missing: Vec<_> = declaration
        .files()
        .into_iter()
        .filter(|file| !repository().join(file).exists())
        .collect();
    assert!(
        missing.is_empty(),
        "installation.toml names missing files: {missing:?}"
    );
}

#[test]
fn the_lock_decodes() {
    read_lock(repository()).unwrap();
}

#[test]
fn the_hub_seed_merges_and_names_hubs_origin() {
    use veoveo_installer::declaration::StepKind;
    let declaration = Declaration::read(repository()).unwrap();
    let hub = declaration
        .steps
        .iter()
        .find_map(|step| match &step.kind {
            StepKind::Hub(hub) => Some(hub),
            _ => None,
        })
        .expect("a Hub step");
    let mut seed = serde_json::json!({});
    for file in &hub.seed {
        let text = std::fs::read_to_string(repository().join(file)).unwrap();
        veoveo_installer::hub::merge_seed(&mut seed, serde_json::from_str(&text).unwrap());
    }
    let origin = veoveo_installer::hub::origin(&seed, &hub.profile).unwrap();
    assert_eq!(origin.scheme(), "https");
}

/// Each identity provider's seed, merged with the K3s fragment, names only the identity
/// provider it defines: the fragment is the same whichever the installation chooses.
#[test]
fn each_identity_seed_merges_with_the_fragment_into_one_provider() {
    for (identity, provider) in [
        ("identity/entra.example.json", "entra"),
        ("identity/keycloak.example.json", "keycloak"),
    ] {
        let mut seed = serde_json::json!({});
        for file in [identity, "kubernetes/hub.example.json"] {
            let text = std::fs::read_to_string(repository().join(file)).unwrap();
            veoveo_installer::hub::merge_seed(&mut seed, serde_json::from_str(&text).unwrap());
        }
        let defined: Vec<_> = seed["identityProviders"]
            .as_array()
            .unwrap()
            .iter()
            .map(|it| it["id"].as_str().unwrap())
            .collect();
        assert_eq!(defined, [provider], "{identity}");
        for section in ["profiles", "authorizationServers", "oidcClients"] {
            for entry in seed[section].as_array().unwrap() {
                assert_eq!(entry["identityProvider"], provider, "{identity}: {section}");
            }
        }
        let origin = veoveo_installer::hub::origin(&seed, "local").unwrap();
        assert_eq!(origin.scheme(), "https");
    }
}

/// The Keycloak alternatives installation.toml names beside the Entra inputs are what
/// OpenShell admits, and the profile is the same provider as the Entra one.
#[test]
fn the_keycloak_alternatives_are_valid_openshell_inputs() {
    use veoveo_installer::openshell::{declared_policy, declared_profile};
    let read = |file: &str| std::fs::read_to_string(repository().join(file)).unwrap();
    declared_policy(&read(
        "kubernetes/policies/hub-computer-keycloak.example.yaml",
    ))
    .unwrap();
    let keycloak = declared_profile(&read(
        "openshell/providers/keycloak-hub-native-control.example.yaml",
    ))
    .unwrap();
    let entra = declared_profile(&read(
        "openshell/providers/entra-hub-native-control.example.yaml",
    ))
    .unwrap();
    assert_eq!(keycloak["id"], entra["id"]);
}

/// The repository's inputs with a lock naming every image the declaration uses, and
/// private deployment IDs for each sandbox that takes one, as recorded states.
fn inputs() -> veoveo_installer::inputs::Inputs {
    use veoveo_installer::{declaration::StepKind, private::Private};
    let declaration = Declaration::read(repository()).unwrap();
    let digest = "sha256:1111111111111111111111111111111111111111111111111111111111111111";
    let mut images = serde_json::Map::new();
    let mut private = String::new();
    for step in &declaration.steps {
        match &step.kind {
            StepKind::Sandboxes(sandboxes) => {
                for sandbox in sandboxes {
                    images.insert(
                        sandbox.image.clone(),
                        format!(
                            "registry.example.com:5000/veoveo/{}@{digest}",
                            sandbox.image
                        )
                        .into(),
                    );
                    if !sandbox.private_environment.is_empty() {
                        private.push_str(&format!("[sandbox.\"{}\".environment]\n", sandbox.key()));
                        for key in &sandbox.private_environment {
                            private.push_str(&format!(
                                "{key} = \"0199a0a0-0000-7000-8000-000000000001\"\n"
                            ));
                        }
                    }
                }
            }
            StepKind::Templates(templates) => {
                for image in templates
                    .iter()
                    .filter_map(|template| template.image.clone())
                {
                    images.insert(
                        image.clone(),
                        format!("registry.example.com:5000/veoveo/{image}@{digest}").into(),
                    );
                }
            }
            _ => {}
        }
    }
    for image in [
        "lore",
        "file-viewer",
        "hub-sdk-cli",
        "postgres",
        "openshell-gateway",
        "openshell-supervisor",
        "openshell-sandbox",
    ] {
        images.insert(
            image.to_owned(),
            format!("registry.example.com:5000/veoveo/{image}@{digest}").into(),
        );
    }
    let lock = serde_json::from_value(serde_json::json!({
        "format": "https://veoveo.ai/formats/component-lock",
        "components": [{
            "name": "veoveo-hub",
            "repository": "https://github.com/VeoveoAI/veoveo-hub",
            "revision": "0123456789abcdef0123456789abcdef01234567"
        }],
        "images": images,
    }))
    .unwrap();
    veoveo_installer::inputs::Inputs {
        repository: repository().to_path_buf(),
        declaration,
        lock,
        private: Private::parse(&private).unwrap(),
    }
}

#[test]
fn every_declared_sandbox_and_template_reads_back_as_declared_once_created() {
    use veoveo_installer::{difference::compare, openshell};
    let inputs = inputs();
    let mut sandboxes = 0;
    for sandbox in inputs.declaration.sandboxes() {
        let request = openshell::sandbox_request(&inputs, sandbox)
            .unwrap_or_else(|error| panic!("sandbox {}: {error:#}", sandbox.key()));
        let declared = openshell::requested_sandbox(&request).unwrap();
        // The gateway canonicalizes the policy it admits again; that changes nothing.
        let mut admitted = request.spec.clone().unwrap();
        admitted.policy = Some(
            openshell_policy::validate_and_canonicalize_sandbox_policy(admitted.policy.unwrap())
                .unwrap(),
        );
        let live = openshell::active_sandbox(&openshell_sdk::raw::proto::Sandbox {
            spec: Some(admitted),
            ..Default::default()
        })
        .unwrap();
        assert_eq!(
            compare(&declared, &live),
            vec![],
            "sandbox {}",
            sandbox.key()
        );
        sandboxes += 1;
    }
    assert!(sandboxes > 0);
    for step in &inputs.declaration.steps {
        if let veoveo_installer::declaration::StepKind::Templates(templates) = &step.kind {
            for template in templates {
                // A template is created with the release note declared beside it, or none.
                let created = openshell::template_proto(&inputs, template).unwrap();
                assert_eq!(
                    created
                        .metadata
                        .as_ref()
                        .and_then(|metadata| metadata.annotations.get(openshell::RELEASE_NOTE)),
                    template.release_note.as_ref(),
                    "template {}",
                    template.name
                );
            }
        }
    }
}

#[test]
fn the_seed_names_each_claim_file_by_its_content() {
    use veoveo_installer::{declaration::StepKind, hub};
    let inputs = inputs();
    let declared = inputs
        .declaration
        .steps
        .iter()
        .find_map(|step| match &step.kind {
            StepKind::Hub(hub) => Some(hub),
            _ => None,
        })
        .unwrap();
    let seed = hub::declared_seed(&inputs, declared).unwrap();
    let claim = inputs.declaration.claim(&declared.claim).unwrap();
    let files = hub::claim_files(&inputs, claim).unwrap();
    let named = hub::named_files(&seed, &claim.directory);
    for (_, file, _) in &files {
        assert!(named.contains(file), "the seed names no {file}");
    }
    assert!(!seed.to_string().contains("@claim:"));
}

/// The defaults of the charts whose values name images by digest, as recorded from
/// `helm show values` of the OpenShell chart at 491b3503d39f3ba83a25a309f52e52e20e304b03.
fn chart_defaults(release: &str) -> serde_json::Value {
    match release {
        "openshell" => serde_json::json!({
            "global": {"image": {"registry": "ghcr.io/nvidia"}},
            "gateway": {"image": {"registry": "", "repository": "openshell/gateway"}},
            "sandboxRuntime": {"image": {"registry": "", "repository": "openshell/sandbox"}},
            "supervisor": {"image": {"registry": "", "repository": "openshell/supervisor"}},
        }),
        _ => serde_json::json!({}),
    }
}

#[test]
fn the_helm_values_name_the_lock_repository_of_each_digest() {
    use veoveo_installer::{declaration::StepKind, helm, inputs::read_lock};
    let lock = read_lock(repository()).unwrap();
    let declaration = Declaration::read(repository()).unwrap();
    for step in &declaration.steps {
        let StepKind::Helm(release) = &step.kind else {
            continue;
        };
        let mut values = serde_json::json!({});
        for file in &release.values {
            let text = std::fs::read_to_string(repository().join(file)).unwrap();
            veoveo_installer::difference::merge_values(
                &mut values,
                veoveo_installer::yaml::value(&text).unwrap(),
            );
        }
        let digests = values.to_string().matches("@digest:").count();
        // A lock that names no image yet, as the template's, cannot be checked.
        if digests == 0 || lock.images().is_empty() {
            continue;
        }
        helm::digest_checks(
            &helm::with_defaults(chart_defaults(&release.release), &values),
            &lock,
        )
        .unwrap_or_else(|error| panic!("{}: {error:#}", release.release));
    }
}

#[test]
fn a_single_step_connects_every_owner_its_apply_needs() {
    use veoveo_installer::{apply, run};
    let inputs = inputs();
    // The OpenShell step that holds Hub's sandbox: replacing Hub is followed by waiting
    // for the workloads that become ready once Hub serves, in Kubernetes.
    let steps = run::selected(&inputs, &["hub".to_owned()]).unwrap();
    let selected: Vec<_> = steps.iter().map(|(_, step)| *step).collect();
    assert!(apply::awaits_hub_dependents(&inputs, selected[0]));
    assert_eq!(
        run::Needs::of_steps(&inputs, &selected),
        run::Needs {
            cluster: true,
            gateway: true
        }
    );
    // Every step reaches what its plan and its apply use.
    for step in &inputs.declaration.steps {
        if apply::awaits_hub_dependents(&inputs, step) {
            assert!(run::Needs::of(&inputs, step).cluster, "{}", step.name);
        }
    }
    let profiles = run::selected(&inputs, &["profiles".to_owned()]).unwrap();
    assert_eq!(
        run::Needs::of(&inputs, profiles[0].1),
        run::Needs {
            cluster: false,
            gateway: true
        }
    );
}

#[test]
fn every_manifest_fills_from_the_lock_or_holds_only_a_marker() {
    use veoveo_installer::{
        declaration::StepKind,
        inputs::is_unrendered,
        kubernetes::{self, Declared},
    };
    let inputs = inputs();
    let mut objects = 0;
    for step in &inputs.declaration.steps {
        let StepKind::Kubernetes(declared) = &step.kind else {
            continue;
        };
        // kubectl renders a kustomization; the check has no kubectl.
        let mut declared = declared.clone();
        declared.kustomize = None;
        for item in kubernetes::declared(&inputs, &declared) {
            match item {
                Declared::Object(_) => objects += 1,
                Declared::Unusable { subject, error } => {
                    assert!(is_unrendered(&error), "{}: {subject}: {error:#}", step.name)
                }
            }
        }
    }
    assert!(objects > 0);
}
