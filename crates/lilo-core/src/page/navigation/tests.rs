use super::*;

fn diff(old: &Navigation, next: &Navigation) -> String {
    let mut out = Vec::new();
    next.write(&mut out, Some(old));
    String::from_utf8(out).unwrap()
}

#[test]
fn unchanged_fields_do_not_cross_the_chrome_boundary() {
    let idle = Navigation::default();
    let loading = Navigation {
        loading: true,
        progress: 0.1,
        ..Navigation::default()
    };
    let tick = Navigation {
        loading: true,
        progress: 0.3,
        ..Navigation::default()
    };
    assert_eq!(diff(&tick, &tick), "");
    assert_eq!(diff(&idle, &loading), r#","isLoading":true,"progress":0.1"#);
    assert_eq!(diff(&loading, &tick), r#","progress":0.3"#);
    assert_eq!(diff(&tick, &idle), r#","isLoading":false,"progress":1"#);
    let forward = Navigation {
        forward: true,
        ..Navigation::default()
    };
    assert_eq!(diff(&idle, &forward), r#","canGoForward":true"#);
}

#[test]
fn a_new_load_clears_the_previous_failure_only_once() {
    let failed = Navigation {
        error: failure(ErrorDomain::Net, "https://example.org/a: CertRevoked", ""),
        ..Navigation::default()
    };
    let idle = Navigation::default();
    assert!(diff(&idle, &failed).contains(r#""navigationErrorUsesHSTS":true"#));
    assert_eq!(diff(&failed, &failed), "");
    let cleared = diff(&failed, &idle);
    assert!(cleared.contains(r#""hasNavigationError":false"#));
    assert!(cleared.contains(r#""navigationErrorURL":"""#));
    assert!(!cleared.contains("example.org"));
}
