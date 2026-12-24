// SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
//
// SPDX-License-Identifier: AGPL-3.0-or-later

//! **The deployment samples name what the workflow actually publishes**, checked the way
//! `packaging.rs` checks that every binary is packaged: read the workflow and the samples, and
//! fail the build when they disagree.
//!
//! `deploy/` holds the two images of grind for the browser, `grind-web-static` (the page, nothing
//! kept) and `grind-web-server` (the page with the documents behind it), each with a
//! `compose.yaml` and a `kubernetes.yaml`, plus the two ways to reach either from outside a
//! cluster, `httproute.yaml` (Gateway API) and `ingress.yaml` (Ingress API), of which a given
//! cluster wants one. All of them are copy-and-run instructions rather than prose, which is
//! exactly what makes them rot silently: nothing about a stale sample fails until somebody pastes
//! it into a terminal.
//!
//! What is checked here is only the agreement *between files* — the things one edit can break
//! in another file, plus one fact about the world that a comment would not hold anybody to:
//! `ingress-nginx` is retired, so neither routing sample may *apply* its annotations, however
//! much both of them discuss it.
//!
//! That the samples run at all is not a unit test's question, since it needs a daemon:
//! `container.yml` starts both Compose files with the images it just built, drives the static
//! one with `ui_web/smoke-static.js` and the server one with `deploy/server/smoke.sh`.
//!
//! Everything is `include_str!`, read at compile time, so this cannot pass by looking in the
//! wrong place at runtime.

const WORKFLOW: &str = include_str!("../../.github/workflows/container.yml");
const DOCKERFILE: &str = include_str!("../../deploy/Dockerfile");
const STATIC_COMPOSE: &str = include_str!("../../deploy/static/compose.yaml");
const STATIC_KUBERNETES: &str = include_str!("../../deploy/static/kubernetes.yaml");
const STATIC_CONFIG: &str = include_str!("../../deploy/static/static-web-server.toml");
const COMPOSE: &str = include_str!("../../deploy/server/compose.yaml");
const COMPOSE_HTTPS: &str = include_str!("../../deploy/server/compose.https.yaml");
const CADDYFILE: &str = include_str!("../../deploy/server/Caddyfile");
const KUBERNETES: &str = include_str!("../../deploy/server/kubernetes.yaml");
const HTTPROUTE: &str = include_str!("../../deploy/httproute.yaml");
const INGRESS: &str = include_str!("../../deploy/ingress.yaml");
const README: &str = include_str!("../../deploy/README.md");

/// A sample with the comments taken out — what the cluster is actually told, as opposed to what
/// the file explains. Both routing samples *discuss* `ingress-nginx` and its annotations at
/// length, so a check that nothing points at that controller has to be able to tell a line of
/// prose from a line of configuration.
fn live_lines(sample: &str) -> String {
    sample
        .lines()
        .filter(|l| !l.trim_start().starts_with('#'))
        .collect::<Vec<_>>()
        .join("\n")
}

#[test]
fn every_sample_deploys_an_image_the_workflow_publishes() {
    for (target, image, samples) in [
        (
            "static",
            "ghcr.io/fwilhe2/grind-web-static",
            [STATIC_COMPOSE, STATIC_KUBERNETES],
        ),
        (
            "server",
            "ghcr.io/fwilhe2/grind-web-server",
            [COMPOSE, KUBERNETES],
        ),
    ] {
        assert!(
            WORKFLOW.contains(&format!("{}: {image}\n", target.to_uppercase())),
            "container.yml no longer builds {image}"
        );
        assert!(
            WORKFLOW.contains(&format!("target: {target}\n"))
                && DOCKERFILE.contains(&format!(" AS {target}\n")),
            "deploy/Dockerfile and container.yml disagree about the target `{target}`"
        );
        for sample in samples {
            assert!(
                live_lines(sample).contains(&format!("{image}:latest")),
                "a sample in deploy/{target}/ does not deploy {image}:latest"
            );
        }
        assert!(
            README.contains(image),
            "deploy/README.md does not name {image}"
        );
    }
    assert!(
        WORKFLOW.contains("image: [grind-web-static, grind-web-server]"),
        "container.yml does not join both images' architectures"
    );
}

#[test]
fn the_static_page_is_served_with_nothing_behind_it() {
    // It keeps no documents, so anything that looks as if it did is a sample gone wrong: no
    // volume, no login, no grind, and as many copies as wanted.
    let (compose, kubernetes) = (live_lines(STATIC_COMPOSE), live_lines(STATIC_KUBERNETES));
    for sample in [&compose, &kubernetes] {
        for absent in ["/documents", "olume", "PASSWORD", "serve", "caddy"] {
            assert!(!sample.contains(absent), "deploy/static/ mentions {absent}");
        }
    }
    assert!(compose.contains(":8080\"") && kubernetes.contains("containerPort: 8080"));
    assert!(live_lines(STATIC_CONFIG).contains("port = 8080"));
    assert!(kubernetes.contains("replicas: 2") && kubernetes.contains("PodDisruptionBudget"));
    // The probes' path, which the server answers only when told to.
    assert_eq!(kubernetes.matches("path: /health\n").count(), 2);
    assert!(live_lines(STATIC_CONFIG).contains("health = true"));
    // The image is the files alone: no stage of grind's own binary is in it.
    let stage = &DOCKERFILE[DOCKERFILE.find(" AS static\n").expect("the static stage")..];
    let stage = &stage[..stage.find("\nFROM ").expect("the stage after it")];
    assert!(!stage.contains("/grind"), "the static image carries grind");
}

#[test]
fn the_static_page_is_tested_as_it_ships() {
    assert!(
        WORKFLOW.contains("node ui_web/smoke-static.js http://127.0.0.1:8080/")
            && WORKFLOW.contains("deploy/static/compose.yaml up"),
        "container.yml no longer drives the page as grind-web-static serves it"
    );
    assert!(
        include_str!("../../ui_web/smoke.sh").contains("smoke-static.js"),
        "ui_web/smoke.sh no longer runs the page without a server"
    );
}

#[test]
fn every_save_is_kept_as_a_version() {
    for (name, sample) in [
        ("Dockerfile", DOCKERFILE),
        ("compose.yaml", COMPOSE),
        ("kubernetes.yaml", KUBERNETES),
    ] {
        assert!(
            live_lines(sample).contains("\"--history\""),
            "{name} runs grind-web-server without --history"
        );
    }
    assert!(
        DOCKERFILE.contains("cp /usr/bin/git "),
        "grind-web-server carries no git, which --history needs"
    );
}

#[test]
fn grind_is_reached_on_loopback_and_only_there() {
    // `grind serve` listens on 127.0.0.1 alone (doc/local-only.md). A published port forwards to
    // an address it is not on, so a proxy shares its network: the ports are the proxy's, and
    // grind's own container declares none.
    let compose = live_lines(COMPOSE);
    let (proxy, grind) = compose.split_once("\n  grind:\n").expect("grind's service");
    assert!(grind.contains("network_mode: \"service:proxy\"") && !grind.contains("ports:"));
    assert!(
        proxy.contains("\"127.0.0.1:${GRIND_PORT:-8080}:8081\""),
        "compose.yaml offers a login over plain HTTP to other computers"
    );
    assert!(grind.contains(r#"["serve", "/documents", "--port", "8080", "--history", "--host", "#));
    let caddy = live_lines(CADDYFILE);
    assert!(caddy.contains("reverse_proxy 127.0.0.1:8080") && caddy.contains("http_port 8081"));
    assert!(caddy.contains("https_port 8443") && COMPOSE_HTTPS.contains("\"443:8443\""));

    let kubernetes = live_lines(KUBERNETES);
    assert!(
        kubernetes
            .contains(r#"args: ["serve", "/documents", "--port", "8080", "--history", "--host", "#),
        "kubernetes.yaml's grind no longer serves /documents on the port the proxy forwards to"
    );
    assert!(
        kubernetes.contains("reverse_proxy 127.0.0.1:8080"),
        "the proxy no longer forwards to grind's loopback port"
    );
    assert!(
        kubernetes.contains(":8081 {") && kubernetes.contains("containerPort: 8081"),
        "the proxy listens on a port its container does not declare"
    );
    assert!(
        kubernetes.contains(":8082 {") && kubernetes.contains("containerPort: 8082"),
        "the probes' port is not the proxy's"
    );
    assert_eq!(
        kubernetes.matches("containerPort:").count(),
        2,
        "only the proxy declares ports; grind has nothing to offer the pod's address"
    );
}

#[test]
fn the_proxy_asks_for_a_login() {
    let caddy = live_lines(CADDYFILE);
    assert!(
        caddy.contains("basic_auth {") && caddy.contains("{$GRIND_USER} {$GRIND_PASSWORD_HASH}"),
        "compose.yaml's proxy no longer asks for a login"
    );
    assert!(
        COMPOSE.contains("${GRIND_PASSWORD_HASH:?"),
        "compose.yaml starts without a password"
    );
    // Whoever reaches the Service could otherwise read, overwrite and delete every document:
    // grind's own checks stop another site's page, not a program.
    let kubernetes = live_lines(KUBERNETES);
    let site = &kubernetes[kubernetes.find(":8081 {").expect("the proxy's site")..];
    let site = &site[..site.find("\n    }").expect("the site's end")];
    assert!(
        site.contains("basic_auth {") && site.contains("{$GRIND_USER} {$GRIND_PASSWORD_HASH}"),
        "the Service's port no longer asks for a login"
    );
    assert_eq!(
        kubernetes.matches("name: grind-web-login").count(),
        2,
        "the login's user and hash are not both read from the grind-web-login Secret"
    );
    // The Secret is made with kubectl, so no password is in the file.
    assert!(
        !kubernetes.contains("kind: Secret"),
        "kubernetes.yaml carries a Secret; the login is made with kubectl, not committed"
    );
    // The probes' port is outside the Service and forwards one read-only path.
    let probe = &kubernetes[kubernetes.find(":8082 {").expect("the probes' site")..];
    let probe = &probe[..probe.find("\n    }").expect("the probes' site's end")];
    assert_eq!(
        probe.matches("reverse_proxy").count(),
        1,
        "the probes' port forwards more than api/v1/hello"
    );
    assert!(probe.contains("handle /api/v1/hello {"));
    assert!(
        !kubernetes.contains("targetPort: probe") && !kubernetes.contains("targetPort: 8082"),
        "the Service reaches the probes' port, which has no login"
    );
}

#[test]
fn a_save_is_the_logins() {
    // Set, not added, so a name the browser sends is gone before grind trusts the header.
    let set = "header_up Remote-User {http.auth.user.id}\n";
    for (name, proxy, grind) in [
        ("compose.yaml", CADDYFILE, COMPOSE),
        ("kubernetes.yaml", KUBERNETES, KUBERNETES),
    ] {
        assert_eq!(
            live_lines(proxy).matches(set).count(),
            1,
            "{name}'s proxy does not say who logged in"
        );
        assert!(
            live_lines(grind).contains(r#""--user-header", "Remote-User"]"#),
            "{name}'s grind does not take the user from the proxy"
        );
    }
}

#[test]
fn grinds_probes_are_on_grinds_container() {
    // The kubelet restarts the container whose probe failed, so a probe of grind belongs to
    // grind's container. It goes through the proxy's probe port, since the pod's address cannot
    // reach loopback, with a Host grind answers to.
    let grind = &KUBERNETES[..KUBERNETES
        .find("- name: proxy")
        .expect("the proxy container")];
    assert_eq!(
        grind.matches("path: /api/v1/hello").count(),
        2,
        "grind's container should carry both the readiness and the liveness probe"
    );
    assert_eq!(grind.matches("port: 8082").count(), 2);
    assert_eq!(
        grind.matches("value: localhost").count(),
        2,
        "a probe without `Host: localhost` is refused by grind as another site's request"
    );
    let proxy = &KUBERNETES[KUBERNETES.find("- name: proxy").unwrap()..];
    assert!(
        proxy.contains("path: /healthz") && !proxy.contains("/api/v1/hello"),
        "the proxy's own probe should ask the proxy, not grind"
    );
    // There is no shell in a distroless image, so an `exec` probe cannot work here.
    assert!(
        !KUBERNETES.contains("exec:"),
        "an exec probe cannot run in a distroless image; use httpGet"
    );
}

#[test]
fn the_proxy_is_pinned() {
    // The request path, so a reschedule must not pick up another Caddy — and one to update.
    let pin = |sample: &'static str| {
        sample
            .lines()
            .map(str::trim)
            .find(|l| l.starts_with("image: docker.io/library/caddy:"))
            .expect("a proxy")
    };
    assert!(
        pin(KUBERNETES).contains("@sha256:"),
        "kubernetes.yaml's proxy is not pinned to a digest"
    );
    assert_eq!(pin(KUBERNETES), pin(COMPOSE));
}

#[test]
fn the_documents_are_one_servers() {
    // Two servers over one directory would take each other's saves for somebody else's.
    let kubernetes = live_lines(KUBERNETES);
    for required in [
        "replicas: 1",
        "type: Recreate",
        "kind: PersistentVolumeClaim",
        "claimName: grind-documents",
        "mountPath: /documents",
        "fsGroup: 65532",
    ] {
        assert!(
            kubernetes.contains(required),
            "kubernetes.yaml no longer says `{required}`"
        );
    }
    assert!(
        !kubernetes.contains("PodDisruptionBudget"),
        "a budget of one available pod over one replica blocks every node drain"
    );
    assert!(
        COMPOSE.contains(":/documents:z"),
        "compose.yaml no longer mounts the documents"
    );
}

#[test]
fn the_pod_is_unprivileged_and_read_only() {
    // The namespace enforces the `restricted` Pod Security Standard, so a pod spec that loses
    // one of these stops being admitted rather than quietly running with more than it needs.
    for required in [
        "pod-security.kubernetes.io/enforce: restricted",
        "runAsNonRoot: true",
        "type: RuntimeDefault",
    ] {
        assert!(
            KUBERNETES.contains(required) && STATIC_KUBERNETES.contains(required),
            "a kubernetes.yaml no longer says `{required}`, which the restricted \
             Pod Security Standard requires of it"
        );
    }
    // Both containers of the server's pod, and the static page's one.
    for required in [
        "readOnlyRootFilesystem: true",
        "allowPrivilegeEscalation: false",
        r#"drop: ["ALL"]"#,
    ] {
        assert_eq!(
            KUBERNETES.matches(required).count(),
            2,
            "kubernetes.yaml says `{required}` of fewer than both containers"
        );
        assert_eq!(
            STATIC_KUBERNETES.matches(required).count(),
            1,
            "deploy/static/kubernetes.yaml no longer says `{required}`"
        );
    }

    for required in ["read_only: true", "- ALL", "no-new-privileges:true"] {
        for (sample, containers) in [(COMPOSE, 2), (STATIC_COMPOSE, 1)] {
            assert_eq!(
                live_lines(sample).matches(required).count(),
                containers,
                "a compose.yaml no longer says `{required}` of every container"
            );
        }
    }
}

#[test]
fn both_routing_samples_point_at_the_service_that_exists() {
    // Two deployments, two routes, one Service name, so that either route reaches either. The Ingress asks for it by the port's *name*, the HTTPRoute by
    // its number — that is the two APIs' own spelling, not a choice made here — so the Service
    // has to keep both.
    for sample in [KUBERNETES, STATIC_KUBERNETES] {
        assert!(
            sample.contains("kind: Service\nmetadata:\n  name: grind-web\n  namespace: grind\n"),
            "a kubernetes.yaml's Service is not the grind-web the routes name"
        );
        assert!(
            sample.contains("targetPort: http"),
            "a kubernetes.yaml's Service lost the named port the Ingress refers to"
        );
        assert!(
            sample.contains("port: 80\n"),
            "a kubernetes.yaml's Service lost port 80, which httproute.yaml's backendRef names"
        );
    }

    for (name, sample) in [("httproute.yaml", HTTPROUTE), ("ingress.yaml", INGRESS)] {
        assert!(
            sample.contains("name: grind-web"),
            "deploy/{name} does not route to the grind-web Service"
        );
        assert!(
            sample.contains("namespace: grind"),
            "deploy/{name} disagrees with kubernetes.yaml about the namespace"
        );
    }

    assert!(
        HTTPROUTE.contains("backendRefs:") && HTTPROUTE.contains("port: 80"),
        "httproute.yaml's backendRef no longer names the Service's port"
    );
    assert!(
        INGRESS.contains("name: http"),
        "ingress.yaml no longer names the Service's http port"
    );

    // grind answers only to the names it was given, so the routes' host must be one of them.
    let host = r#""--host", "grind.example.com""#;
    assert!(
        KUBERNETES.contains(host),
        "kubernetes.yaml's --host is not the routes' host"
    );
    for (name, sample) in [("httproute.yaml", HTTPROUTE), ("ingress.yaml", INGRESS)] {
        assert!(
            live_lines(sample).contains("grind.example.com"),
            "deploy/{name} serves a host kubernetes.yaml's --host does not name"
        );
    }
}

#[test]
fn the_gateway_api_sample_is_on_the_ga_group_version() {
    // GatewayClass, Gateway and HTTPRoute are GA. A sample that drifted back to an alpha or beta
    // group would be telling people to write something their cluster may no longer serve.
    assert!(
        HTTPROUTE.contains("apiVersion: gateway.networking.k8s.io/v1"),
        "httproute.yaml is not on the GA Gateway API group version"
    );
    for prerelease in [
        "gateway.networking.k8s.io/v1alpha2",
        "gateway.networking.k8s.io/v1beta1",
    ] {
        assert!(
            !live_lines(HTTPROUTE).contains(prerelease),
            "httproute.yaml uses the pre-GA group version {prerelease}"
        );
    }

    // The one redirect this file needs is HTTP to HTTPS, which is Core conformance — a scheme
    // redirect with a 301. Anything Extended (the subpath rewrite, a path redirect) stays
    // commented, since it needs the controller's conformance report checked first.
    assert!(
        HTTPROUTE.contains("type: RequestRedirect") && HTTPROUTE.contains("scheme: https"),
        "httproute.yaml lost the HTTP-to-HTTPS redirect"
    );
    assert!(
        !live_lines(HTTPROUTE).contains("URLRewrite"),
        "httproute.yaml promotes an Extended-conformance filter into the applied manifest; \
         the subpath variant is commented on purpose"
    );
}

#[test]
fn neither_routing_sample_points_at_the_retired_controller() {
    // `kubernetes/ingress-nginx` reached end of life on 31 March 2026: archived, no releases and
    // no security fixes, in something that sits in the HTTP data path. Both files *discuss* it —
    // that is the whole explanation for why there are two of them — so this reads what the
    // cluster is told rather than what the comments say.
    for (name, sample) in [("httproute.yaml", HTTPROUTE), ("ingress.yaml", INGRESS)] {
        let live = live_lines(sample);
        assert!(
            !live.contains("nginx.ingress.kubernetes.io/"),
            "deploy/{name} applies an ingress-nginx annotation; that controller is retired"
        );
        assert!(
            !live.contains("ingressClassName: nginx"),
            "deploy/{name} defaults to the retired ingress-nginx controller"
        );
    }
}
