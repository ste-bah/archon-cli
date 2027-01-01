use super::*;

mod identity_resolution_tests {
    use std::collections::HashMap;

    use super::*;
    use crate::auth::{AuthProvider, CodexCredentials, OAuthCredentials};
    use crate::types::Secret;

    fn oauth_auth() -> AuthProvider {
        AuthProvider::OAuthToken(OAuthCredentials {
            access_token: Secret::new("sk-ant-oat-test".to_string()),
            refresh_token: Secret::new("refresh".to_string()),
            expires_at: chrono::Utc::now() + chrono::Duration::hours(1),
            scopes: vec!["user".to_string()],
            subscription_type: "pro".to_string(),
        })
    }

    fn codex_auth() -> AuthProvider {
        AuthProvider::CodexOAuthToken(CodexCredentials {
            access_token: Secret::new("codex-access".to_string()),
            refresh_token: Secret::new("codex-refresh".to_string()),
            expires_at: chrono::Utc::now() + chrono::Duration::hours(1),
            account_id: "acct".to_string(),
        })
    }

    #[test]
    fn oauth_token_forces_spoof_identity() {
        let mode = resolve_identity_mode(&oauth_auth(), false, &IdentityConfigView::default());

        match mode {
            IdentityMode::Spoof { betas, .. } => assert!(
                betas.iter().any(|beta| beta == "oauth-2025-04-20"),
                "OAuth spoof mode must send the OAuth beta"
            ),
            other => panic!("OAuth auth must force spoof identity, got {other:?}"),
        }
    }

    #[test]
    fn bearer_token_forces_spoof_identity() {
        let auth = AuthProvider::BearerToken(Secret::new("sk-ant-oat-test".to_string()));
        let mode = resolve_identity_mode(&auth, false, &IdentityConfigView::default());

        assert!(
            matches!(mode, IdentityMode::Spoof { .. }),
            "Bearer auth must force spoof identity because OAuth env tokens resolve as bearer"
        );
    }

    #[test]
    fn api_key_respects_clean_identity_config() {
        let auth = AuthProvider::ApiKey(Secret::new("sk-ant-api03-test".to_string()));
        let mode = resolve_identity_mode(&auth, false, &IdentityConfigView::default());

        assert!(matches!(mode, IdentityMode::Clean));
    }

    #[test]
    fn api_key_respects_custom_identity_config() {
        let auth = AuthProvider::ApiKey(Secret::new("sk-ant-api03-test".to_string()));
        let mut extra = HashMap::new();
        extra.insert("x-extra".to_string(), "yes".to_string());
        let custom = CustomIdentityConfigView {
            user_agent: "custom-agent",
            x_app: "custom-app",
            extra_headers: Some(&extra),
        };
        let config = IdentityConfigView {
            mode: "custom",
            custom: Some(custom),
            ..IdentityConfigView::default()
        };

        let mode = resolve_identity_mode(&auth, false, &config);

        match mode {
            IdentityMode::Custom {
                user_agent,
                x_app,
                extra_headers,
            } => {
                assert_eq!(user_agent, "custom-agent");
                assert_eq!(x_app, "custom-app");
                assert_eq!(
                    extra_headers.get("x-extra").map(String::as_str),
                    Some("yes")
                );
            }
            other => panic!("custom config should produce custom identity, got {other:?}"),
        }
    }

    #[test]
    fn force_spoof_overrides_clean_config() {
        let auth = AuthProvider::ApiKey(Secret::new("sk-ant-api03-test".to_string()));
        let mode = resolve_identity_mode(&auth, true, &IdentityConfigView::default());

        assert!(matches!(mode, IdentityMode::Spoof { .. }));
    }

    #[test]
    fn codex_oauth_does_not_force_anthropic_spoof() {
        let mode = resolve_identity_mode(&codex_auth(), false, &IdentityConfigView::default());

        assert!(
            matches!(mode, IdentityMode::Clean),
            "Codex OAuth is for OpenAI Responses and must not trigger Anthropic spoofing"
        );
    }
}

mod beta_validation_cache_tests;
