use super::security::is_allowed_external_uri;

#[test]
    fn external_links_allow_only_web_and_mail_schemes() {
        assert!(is_allowed_external_uri("https://example.com/a?b=1"));
        assert!(is_allowed_external_uri("http://example.com"));
        assert!(is_allowed_external_uri("mailto:user@example.com"));
        assert!(is_allowed_external_uri("HTTPS://example.com"));

        assert!(!is_allowed_external_uri("file:///etc/passwd"));
        assert!(!is_allowed_external_uri("javascript:alert(1)"));
        assert!(!is_allowed_external_uri("app://bundle/index.html"));
        assert!(!is_allowed_external_uri("ftp://example.com"));
        assert!(!is_allowed_external_uri("not a uri"));
        assert!(!is_allowed_external_uri("https:"));
    }
