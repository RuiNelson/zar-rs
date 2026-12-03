pub(crate) fn should_disable_accesskit(active_viewports: impl IntoIterator<Item = bool>) -> bool {
    !active_viewports.into_iter().any(|active| active)
}

pub(crate) fn should_disable_after_removal(
    removed_active: bool,
    active_viewports: impl IntoIterator<Item = bool>,
) -> bool {
    removed_active && should_disable_accesskit(active_viewports)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeps_accessibility_enabled_while_any_viewport_is_active() {
        assert!(!should_disable_accesskit([true, true]));
        assert!(!should_disable_accesskit([true, false]));
        assert!(!should_disable_accesskit([false, true]));
        assert!(should_disable_accesskit([false, false]));
    }

    #[test]
    fn disables_accessibility_when_the_last_active_viewport_is_removed() {
        assert!(should_disable_after_removal(true, [false]));
        assert!(!should_disable_after_removal(true, [true]));
        assert!(!should_disable_after_removal(false, [false]));
    }
}
