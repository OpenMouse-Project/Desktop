//! Embedded udev rule must match packaging/linux/99-openmouse.rules per line.

pub const UDEV_RULES: &str = include_str!("../../../packaging/linux/99-openmouse.rules");
pub const INSTALL_SCRIPT: &str = include_str!("../../../packaging/linux/install-linux.sh");

#[cfg(test)]
mod tests {
    use super::*;

    fn rule_lines(text: &str) -> Vec<String> {
        text.lines()
            .map(|l| l.trim().to_string())
            .filter(|l| l.contains("SUBSYSTEM=="))
            .collect()
    }

    #[test]
    fn udev_rule_matches_install_script() {
        // The installer must ship the rules file itself (no drift-prone
        // heredoc copy), and every rule line must be vendor-scoped.
        let from_rules = rule_lines(UDEV_RULES);
        assert!(!from_rules.is_empty(), "rules file has vendor-scoped lines");
        assert!(
            from_rules.iter().all(|l| l.contains("ATTRS{idVendor}==")),
            "every rule line is vendor-scoped: {from_rules:?}"
        );
        assert!(
            INSTALL_SCRIPT.contains("install -Dm644 \"$SCRIPT_DIR/99-openmouse.rules\""),
            "installer copies the shipped rules file"
        );
        assert!(
            rule_lines(INSTALL_SCRIPT).is_empty(),
            "installer embeds no rule lines of its own"
        );
    }
}
