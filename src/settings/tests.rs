    use super::*;

    fn temp_dir(name: &str) -> PathBuf {
        let unique = format!(
            "maimakterion-settings-{}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|duration| duration.as_nanos())
                .unwrap_or(0),
            name
        );
        let dir = std::env::temp_dir().join(unique);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn defaults_when_missing() {
        let settings = load_from(&temp_dir("missing").join("settings.json"));
        assert_eq!(settings.ollama_url, DEFAULT_OLLAMA_URL);
        assert_eq!(settings.num_ctx, DEFAULT_NUM_CTX);
        assert!(settings.default_model.is_none());
        assert!(settings.search_enabled);
    }

    #[test]
    fn roundtrips() {
        let dir = temp_dir("roundtrip");
        let path = dir.join("settings.json");
        let settings = Settings {
            ollama_url: "http://192.168.1.2:11434".to_string(),
            default_model: Some("qwen4:latest".to_string()),
            num_ctx: 8192,
            show_generation_time: false,
            show_first_token_time: true,
            show_generation_speed: false,
            search_enabled: false,
        };
        save_to(&path, &settings).unwrap();
        let loaded = load_from(&path);
        assert_eq!(loaded.ollama_url, settings.ollama_url);
        assert_eq!(loaded.default_model.as_deref(), Some("qwen4:latest"));
        assert_eq!(loaded.num_ctx, 8192);
        assert!(!loaded.show_generation_time);
        assert!(loaded.show_first_token_time);
        assert!(!loaded.show_generation_speed);
        assert!(!loaded.search_enabled);
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn cleans_and_validates() {
        assert_eq!(
            Settings::clean_url("  http://localhost:11434/ ").as_deref(),
            Some("http://localhost:11434")
        );
        assert!(Settings::clean_url("localhost:11434").is_none());
        assert!(Settings::clean_url("").is_none());

        let settings = validate(Settings {
            ollama_url: "not a url".to_string(),
            default_model: Some("  ".to_string()),
            num_ctx: 1,
            show_generation_time: false,
            show_first_token_time: false,
            show_generation_speed: true,
            search_enabled: true,
        });
        assert!(settings.search_enabled);
        assert_eq!(settings.ollama_url, DEFAULT_OLLAMA_URL);
        assert_eq!(settings.num_ctx, DEFAULT_NUM_CTX);
        assert!(settings.default_model.is_none());
        assert!(settings.search_enabled);
        assert!(!settings.show_generation_time);
        assert!(!settings.show_first_token_time);
        assert!(settings.show_generation_speed);
    }
