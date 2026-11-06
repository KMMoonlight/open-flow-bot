//! 辅助模型调用的候选路由。
//!
//! 规则：显式配了 task 的 provider/model 就用它（没配 provider 则跟随主 provider）；
//! 配了 fallback model 同理；主聊天路由永远排在最后；重复项去掉——否则一条配错的
//! 路由会让调用方对同一个端点重试两次。
//!
//! 辅助调用（记忆抽取、压缩摘要、Smart 审批、vision）可能被设置单独指定
//! provider/model，也可能沿用主模型。这里只做一件事：把"显式指定 → 回退指定 →
//! 主模型"按优先级排成去重后的候选列表，由调用方逐个尝试。

/// `[显式 fallback] → 主模型` 的候选列表，按优先级排列并去重。
pub(crate) fn auxiliary_route_list(
    provider: Option<&str>,
    model: Option<&str>,
    fallback_provider: Option<&str>,
    fallback_model: Option<&str>,
    primary_provider: &str,
    primary_model: &str,
) -> Vec<(String, String)> {
    let mut routes: Vec<(String, String)> = vec![];
    if let Some(model) = model {
        routes.push((
            provider.unwrap_or(primary_provider).to_string(),
            model.to_string(),
        ));
    }
    if let Some(model) = fallback_model {
        routes.push((
            fallback_provider.unwrap_or(primary_provider).to_string(),
            model.to_string(),
        ));
    }
    routes.push((primary_provider.to_string(), primary_model.to_string()));
    let mut deduped = Vec::with_capacity(routes.len());
    for route in routes {
        if !deduped
            .iter()
            .any(|existing: &(String, String)| existing == &route)
        {
            deduped.push(route);
        }
    }
    deduped
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn auxiliary_routes_prefer_configured_models() {
        let routes =
            auxiliary_route_list(Some("openai"), Some("gpt-5"), None, None, "mock", "mock-1");
        assert_eq!(
            routes,
            vec![
                ("openai".to_string(), "gpt-5".to_string()),
                ("mock".to_string(), "mock-1".to_string()),
            ]
        );
    }

    #[test]
    fn auxiliary_routes_dedupe_repeated_entries() {
        let routes = auxiliary_route_list(None, None, None, None, "openai", "gpt-5");
        assert_eq!(routes, vec![("openai".to_string(), "gpt-5".to_string())]);
    }

    #[test]
    fn auxiliary_routes_try_task_then_fallback_then_primary() {
        let routes = auxiliary_route_list(
            Some("openai"),
            Some("gpt-4o-mini"),
            Some("anthropic"),
            Some("claude-haiku-5-5"),
            "anthropic",
            "claude-sonnet-5-5",
        );
        assert_eq!(
            routes,
            vec![
                ("openai".to_string(), "gpt-4o-mini".to_string()),
                ("anthropic".to_string(), "claude-haiku-5-5".to_string()),
                ("anthropic".to_string(), "claude-sonnet-5-5".to_string()),
            ]
        );
    }

    #[test]
    fn auxiliary_routes_inherit_the_primary_provider_and_dedupe() {
        // A model without a provider uses the chat provider.
        let routes = auxiliary_route_list(
            None,
            Some("gpt-4o-mini"),
            None,
            Some("claude-sonnet-5-5"),
            "anthropic",
            "claude-sonnet-5-5",
        );
        assert_eq!(
            routes,
            vec![
                ("anthropic".to_string(), "gpt-4o-mini".to_string()),
                ("anthropic".to_string(), "claude-sonnet-5-5".to_string()),
            ]
        );

        // An unconfigured task leaves only the primary route.
        let routes = auxiliary_route_list(None, None, None, None, "openai", "gpt-5");
        assert_eq!(routes, vec![("openai".to_string(), "gpt-5".to_string())]);

        // A task route identical to the primary route is not retried.
        let routes =
            auxiliary_route_list(Some("openai"), Some("gpt-5"), None, None, "openai", "gpt-5");
        assert_eq!(routes, vec![("openai".to_string(), "gpt-5".to_string())]);
    }
}
