//! What a token may do (API2). Scopes are `resource:action`; each `:write` also allows its `:read`.
//! Nothing about the account itself (password, two-factor, sessions, recovery codes, tokens and
//! connected apps, deleting it), nor anything an Administrator does, is reachable with any scope:
//! those stay with a signed-in browser.

use std::collections::BTreeSet;

/// Every scope, in the order screens list them, with its short label. Shown under Read (seeing) or
/// Read and change (the rest).
pub const ALL: &[(&str, &str)] = &[
    ("profile:read", "Your username"),
    ("goals:read", "Goals, tasks and risks"),
    ("goals:write", "Goals, tasks and risks"),
    ("sharing:read", "Roles, offers and shares"),
    ("sharing:write", "Roles, offers and shares"),
    ("teams:read", "Teams"),
    ("teams:write", "Teams"),
    ("focus:read", "Focus and Updates"),
    ("focus:write", "Focus and Updates"),
    ("calendar:read", "Working calendar"),
    ("calendar:write", "Working calendar"),
];

/// `read` for scopes that only see, `change` for the rest.
pub fn group(scope: &str) -> &'static str {
    if scope.ends_with(":read") { "read" } else { "change" }
}

/// A scope with its label, for the consent page and Settings.
#[derive(Debug, Clone)]
pub struct ScopeInfo {
    pub scope: &'static str,
    pub label: &'static str,
    pub change: bool,
}

/// A set of known scopes.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Scopes(BTreeSet<&'static str>);

impl Scopes {
    /// Parses a space-separated list. Unknown scopes are an error, naming the first one.
    pub fn parse(s: &str) -> std::result::Result<Scopes, String> {
        Self::from_strs(s.split_ascii_whitespace())
    }

    pub fn from_strs<'a>(it: impl IntoIterator<Item = &'a str>) -> std::result::Result<Scopes, String> {
        let mut set = BTreeSet::new();
        for s in it {
            let known = ALL.iter().find(|(k, _)| *k == s).ok_or_else(|| s.to_string())?;
            set.insert(known.0);
        }
        Ok(Scopes(set))
    }

    /// Stored scopes: ones no longer known are dropped rather than refusing the token.
    pub fn stored(s: &str) -> Scopes {
        Self::from_strs(s.split_ascii_whitespace().filter(|s| ALL.iter().any(|(k, _)| k == s))).unwrap_or_default()
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// Whether this set allows `scope` (a `:write` allows its `:read`).
    pub fn allows(&self, scope: &str) -> bool {
        self.0.contains(scope)
            || scope
                .strip_suffix(":read")
                .is_some_and(|res| self.0.iter().any(|s| s.strip_suffix(":write") == Some(res)))
    }

    pub fn is_subset(&self, other: &Scopes) -> bool {
        self.0.is_subset(&other.0)
    }

    pub fn union(&self, other: &Scopes) -> Scopes {
        Scopes(self.0.union(&other.0).copied().collect())
    }

    /// The scopes with their labels, in the order of [`ALL`].
    pub fn infos(&self) -> Vec<ScopeInfo> {
        ALL.iter().filter(|(k, _)| self.0.contains(k)).map(|(k, l)| info(k, l)).collect()
    }
}

impl std::fmt::Display for Scopes {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let list: Vec<&str> = ALL.iter().map(|(k, _)| *k).filter(|k| self.0.contains(k)).collect();
        f.write_str(&list.join(" "))
    }
}

/// Every scope with its label.
pub fn all_infos() -> Vec<ScopeInfo> {
    ALL.iter().map(|(k, l)| info(k, l)).collect()
}

fn info(scope: &'static str, label: &'static str) -> ScopeInfo {
    ScopeInfo { scope, label, change: group(scope) == "change" }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_known_scopes_only() {
        let s = Scopes::parse("goals:read  teams:write").unwrap();
        assert_eq!(s.to_string(), "goals:read teams:write");
        assert_eq!(Scopes::parse("goals:read admin").unwrap_err(), "admin");
        assert!(Scopes::parse("").unwrap().is_empty());
        assert_eq!(Scopes::stored("goals:read gone:read").to_string(), "goals:read");
    }

    #[test]
    fn write_allows_read() {
        let s = Scopes::parse("goals:write").unwrap();
        assert!(s.allows("goals:read") && s.allows("goals:write"));
        assert!(!s.allows("teams:read"));
        for (k, l) in ALL {
            assert!(l.len() <= 24, "{k}: keep labels short");
        }
    }

    #[test]
    fn nothing_about_the_account_or_administration_is_a_scope() {
        for (k, _) in ALL {
            assert!(
                !["admin", "account", "password", "session", "token", "recovery", "2fa", "signup", "app"]
                    .iter()
                    .any(|w| k.contains(w)),
                "{k}"
            );
        }
    }
}
