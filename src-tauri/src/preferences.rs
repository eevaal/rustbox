use crate::{
    model::{Data, Result, Rule},
    routing::RouteRule,
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::BTreeMap;

#[derive(Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Profile {
    #[default]
    Default,
    Games,
    Work,
    Browser,
}

#[derive(Clone, Default, Serialize, Deserialize)]
struct Settings {
    #[serde(default)]
    policy: crate::network::Policy,
    selected: Option<String>,
    rules: Vec<Rule>,
    routes: Vec<RouteRule>,
    auto_failover: bool,
}

// Keep the live settings in Data so existing stores migrate without duplicating
// credentials or keeping a second, stale copy of the active configuration.
#[derive(Clone, Default, Serialize, Deserialize)]
pub struct Profiles {
    pub active: Profile,
    saved: BTreeMap<Profile, Settings>,
}

impl Data {
    fn settings(&self) -> Settings {
        Settings {
            policy: self.policy.clone(),
            selected: self.selected.clone(),
            rules: self.rules.clone(),
            routes: self.routes.clone(),
            auto_failover: self.auto_failover,
        }
    }

    pub fn copy_profile(&mut self, profile: Profile) -> Result<()> {
        if profile == self.profiles.active {
            return Err("Выберите другой профиль".into());
        }
        self.profiles.saved.insert(profile, self.settings());
        Ok(())
    }

    pub fn switch_profile(&mut self, profile: Profile) {
        let current = self.profiles.active;
        if profile == current {
            return;
        }
        self.profiles.saved.insert(current, self.settings());
        let next = self.profiles.saved.remove(&profile).unwrap_or_default();
        self.selected = next.selected.or_else(|| self.selected.clone());
        self.policy = next.policy;
        self.rules = next.rules;
        self.routes = next.routes;
        self.auto_failover = next.auto_failover;
        self.profiles.active = profile;
    }

    pub fn repair_selections(&mut self) {
        let fallback = self.nodes.first().map(|n| &n.id);
        let ids: std::collections::HashSet<_> = self.nodes.iter().map(|n| &n.id).collect();
        let repair = |policy: &mut crate::network::Policy, rules: &mut Vec<Rule>| {
            policy.pool.retain(|id| ids.contains(id));
            if policy.pool.len() < 2 {
                policy.pool.clear();
            }
            policy.sites.retain(|_, id| ids.contains(id));
            for rule in rules {
                if rule.node.as_ref().is_some_and(|id| !ids.contains(id)) {
                    rule.node = None;
                    rule.action = crate::model::Action::Block;
                }
            }
        };
        repair(&mut self.policy, &mut self.rules);
        for saved in self.profiles.saved.values_mut() {
            repair(&mut saved.policy, &mut saved.rules);
        }
        for id in std::iter::once(&mut self.selected)
            .chain(self.profiles.saved.values_mut().map(|s| &mut s.selected))
        {
            if !id.as_ref().is_some_and(|id| ids.contains(id)) {
                *id = fallback.cloned();
            }
        }
    }

    pub fn profile_summaries(&self) -> Value {
        use Profile::*;
        let mut rows = vec![];
        for profile in [Default, Games, Work, Browser] {
            let (selected, rules, routes, failover) = if profile == self.profiles.active {
                (
                    &self.selected,
                    self.rules.len(),
                    self.routes.len(),
                    self.auto_failover,
                )
            } else if let Some(s) = self.profiles.saved.get(&profile) {
                (&s.selected, s.rules.len(), s.routes.len(), s.auto_failover)
            } else {
                (&self.selected, 0, 0, false)
            };
            rows.push(json!({"profile":profile, "selected":selected, "rules":rules, "routes":routes, "autoFailover":failover}));
        }
        Value::Array(rows)
    }
}

// Color indices refer to the five fixed RustBox swatches in the same order as
// the CSS variables. Windows DWM expects COLORREF (BGR).
pub const COLORS: [u32; 5] = [0x130c03, 0x382f25, 0x62584b, 0xb5b1ae, 0xc8d3db];

#[derive(Clone, Copy, PartialEq, Debug, Serialize, Deserialize)]
pub struct Theme {
    pub bg: usize,
    pub surface: usize,
    pub line: usize,
    pub muted: usize,
    pub text: usize,
}

impl Default for Theme {
    fn default() -> Self {
        Self {
            bg: 0,
            surface: 1,
            line: 2,
            muted: 3,
            text: 4,
        }
    }
}

impl Theme {
    pub fn validate(self) -> Result<()> {
        let dark = |color| matches!(color, 0 | 1);
        let light = |color| matches!(color, 3 | 4);
        if ((dark(self.bg) && dark(self.surface) && light(self.text) && light(self.muted))
            || (light(self.bg) && light(self.surface) && dark(self.text) && dark(self.muted)))
            && self.line < COLORS.len()
            && self.line != self.bg
            && self.line != self.surface
        {
            Ok(())
        } else {
            Err("Выберите контрастные цвета текста, фона и границ".into())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn profile_selection_and_rules_are_independent() {
        let mut data = crate::model::fixture();
        let original = data.selected.clone();
        data.auto_failover = true;
        data.copy_profile(Profile::Work).unwrap();
        data.switch_profile(Profile::Games);
        assert!(data.rules.is_empty() && !data.auto_failover);
        data.selected = Some(data.nodes[1].id.clone());
        data.switch_profile(Profile::Work);
        assert!(data.auto_failover && data.rules.len() == 3);
        data.rules.clear();
        data.switch_profile(Profile::Default);
        assert_eq!(data.rules.len(), 3);
        assert_eq!(data.selected, original);
        data.nodes.pop();
        data.repair_selections();
        data.switch_profile(Profile::Games);
        assert_eq!(data.selected, original);
    }

    #[test]
    fn theme_requires_contrast_and_known_colors() {
        let mut theme = Theme::default();
        assert!(theme.validate().is_ok());
        theme.text = 1;
        assert!(theme.validate().is_err());
        theme.text = 99;
        assert!(theme.validate().is_err());
    }
}
