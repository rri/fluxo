//! Organizations of teams and their policies (docs/teams.md §1, T5–T12, P1–P3).
//!
//! There's one kind of team. Any team may have a parent, and so children and siblings. Every team
//! heads an organization: itself and everything beneath it. An organization never grants access
//! to goals (principle 6); it only decides which teams can see each other's names and share goals
//! with each other, and who manages what (principles 3 and 4).
//!
//! A policy names, for each of "may share with us", "we may share to" and "can see our name",
//! the set of relations (seen from the team) that are allowed (P1). Limits on a team keep its
//! whole organization to partners inside it (P2). Teams in different organizations are never
//! related, so nothing ever crosses between them.
//!
//! Any row of a policy (one relation, across all three rules) can be **inherited**: it then takes
//! the effective value of the same row on the team above, all the way up. New teams inherit every
//! row (P19); a team with no parent uses its own values. Inheriting is a default, not a limit: a
//! team beneath can set its own row again. Limits are ceilings, which can't be loosened.
//!
//! A share takes effect as soon as it's made (P4): there's no step where the receiving team accepts
//! it, since any of its members could, and any can stop it.

use std::collections::{HashMap, HashSet};

use crate::access::Id;

/// How another team is related to a team, from that team's point of view.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Relation {
    Parent,
    Child,
    Sibling,
    /// Above, but not the parent.
    Ancestor,
    /// Below, but not a child.
    Descendant,
    /// Anywhere else in the same organization.
    Rest,
}

impl Relation {
    pub const ALL: [Relation; 6] = [
        Relation::Parent,
        Relation::Child,
        Relation::Sibling,
        Relation::Ancestor,
        Relation::Descendant,
        Relation::Rest,
    ];

    pub fn bit(self) -> i64 {
        match self {
            Relation::Parent => 1,
            Relation::Child => 2,
            Relation::Sibling => 4,
            Relation::Ancestor => 8,
            Relation::Descendant => 16,
            Relation::Rest => 32,
        }
    }

    pub fn key(self) -> &'static str {
        match self {
            Relation::Parent => "parent",
            Relation::Child => "children",
            Relation::Sibling => "siblings",
            Relation::Ancestor => "ancestors",
            Relation::Descendant => "descendants",
            Relation::Rest => "rest",
        }
    }

    /// The row's name on a policy: other teams, by where they sit relative to the team the
    /// policy applies to (which may be a team beneath, inheriting it).
    pub fn label(self) -> &'static str {
        match self {
            Relation::Parent => "Parent team",
            Relation::Child => "Child teams",
            Relation::Sibling => "Sibling teams",
            Relation::Ancestor => "Teams further above",
            Relation::Descendant => "Teams further below",
            Relation::Rest => "All other teams in the organization",
        }
    }

    /// Rows that can never match for a team with no parent (but still pass on when inherited).
    pub fn needs_a_parent(self) -> bool {
        matches!(self, Relation::Parent | Relation::Sibling | Relation::Ancestor)
    }
}

/// All six relations: the whole organization.
pub const WHOLE_ORG: i64 = 63;

/// What a policy rule is about.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Rule {
    ShareIn,
    ShareOut,
    Name,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Policy {
    pub share_in: i64,
    pub share_out: i64,
    pub name_visible: i64,
    pub ceil_share_in: bool,
    pub ceil_share_out: bool,
    pub ceil_names: bool,
    /// Rows (relation bits) taken from the team above. New teams take them all (P19); the
    /// default here is none, so a policy built in code means just what it says.
    pub inherit_rows: i64,
}

impl Default for Policy {
    /// Open to the whole organization (T10).
    fn default() -> Self {
        Policy {
            share_in: WHOLE_ORG,
            share_out: WHOLE_ORG,
            name_visible: WHOLE_ORG,
            ceil_share_in: false,
            ceil_share_out: false,
            ceil_names: false,
            inherit_rows: 0,
        }
    }
}

impl Policy {
    fn bits(&self, rule: Rule) -> i64 {
        match rule {
            Rule::ShareIn => self.share_in,
            Rule::ShareOut => self.share_out,
            Rule::Name => self.name_visible,
        }
    }
    fn ceiling(&self, rule: Rule) -> bool {
        match rule {
            Rule::ShareIn => self.ceil_share_in,
            Rule::ShareOut => self.ceil_share_out,
            Rule::Name => self.ceil_names,
        }
    }
}

/// `own` with the rows it inherits taken from `up` (the parent's effective policy). Limits are
/// never inherited: the parent's apply anyway, through [`Forest::allows`].
pub fn inherit(own: &Policy, up: &Policy) -> Policy {
    let take = |mine: i64, theirs: i64| (mine & !own.inherit_rows) | (theirs & own.inherit_rows);
    Policy {
        share_in: take(own.share_in, up.share_in),
        share_out: take(own.share_out, up.share_out),
        name_visible: take(own.name_visible, up.name_visible),
        ..own.clone()
    }
}

#[derive(Clone, Debug)]
pub struct Team {
    pub id: Id,
    pub name: String,
    pub parent: Option<Id>,
    pub policy: Policy,
}

/// Some or all of the teams of one or more organizations. Teams whose parent isn't loaded are treated as
/// roots, so load whole organizations.
#[derive(Clone, Debug, Default)]
pub struct Forest {
    pub teams: HashMap<Id, Team>,
    children: HashMap<Id, Vec<Id>>,
    /// Each team's policy with inherited rows filled in from above.
    effective: HashMap<Id, Policy>,
}

impl Forest {
    pub fn new(teams: impl IntoIterator<Item = Team>) -> Forest {
        let teams: HashMap<Id, Team> = teams.into_iter().map(|t| (t.id, t)).collect();
        let mut children: HashMap<Id, Vec<Id>> = HashMap::new();
        for t in teams.values() {
            if let Some(p) = t.parent.filter(|p| teams.contains_key(p)) {
                children.entry(p).or_default().push(t.id);
            }
        }
        for v in children.values_mut() {
            v.sort_by(|a, b| teams[a].name.to_lowercase().cmp(&teams[b].name.to_lowercase()).then(a.cmp(b)));
        }
        let mut f = Forest { teams, children, effective: HashMap::new() };
        // Top down: a team's inherited rows come from its parent's effective policy.
        let mut order: Vec<Id> = f.roots();
        let mut i = 0;
        while i < order.len() {
            let kids = f.children(order[i]).to_vec();
            order.extend(kids);
            i += 1;
        }
        for id in order {
            let own = f.teams[&id].policy.clone();
            let p = match f.parent(id).and_then(|p| f.effective.get(&p)) {
                Some(up) => inherit(&own, up),
                None => own,
            };
            f.effective.insert(id, p);
        }
        // Teams in a loop (which moves refuse to make) have no root: they keep their own values.
        for (id, t) in &f.teams {
            f.effective.entry(*id).or_insert_with(|| t.policy.clone());
        }
        f
    }

    /// The policy that applies to `id`: its own rows, and its parent's where it inherits.
    pub fn effective(&self, id: Id) -> Option<&Policy> {
        self.effective.get(&id)
    }

    pub fn parent(&self, id: Id) -> Option<Id> {
        self.teams.get(&id).and_then(|t| t.parent).filter(|p| self.teams.contains_key(p))
    }

    pub fn children(&self, id: Id) -> &[Id] {
        self.children.get(&id).map(Vec::as_slice).unwrap_or(&[])
    }

    /// From `id` up to its root, `id` first. Stops at a loop (which moves refuse to create).
    pub fn chain(&self, id: Id) -> Vec<Id> {
        let mut out = vec![id];
        let mut cur = self.parent(id);
        while let Some(p) = cur {
            if out.contains(&p) {
                break;
            }
            out.push(p);
            cur = self.parent(p);
        }
        out
    }

    pub fn root(&self, id: Id) -> Id {
        *self.chain(id).last().expect("a chain has its start")
    }

    /// `id` and everything beneath it.
    pub fn subtree(&self, id: Id) -> HashSet<Id> {
        let mut out = HashSet::from([id]);
        let mut stack = vec![id];
        while let Some(i) = stack.pop() {
            for &c in self.children(i) {
                if out.insert(c) {
                    stack.push(c);
                }
            }
        }
        out
    }

    pub fn roots(&self) -> Vec<Id> {
        let mut v: Vec<Id> = self.teams.keys().copied().filter(|t| self.parent(*t).is_none()).collect();
        v.sort_by(|a, b| self.teams[a].name.to_lowercase().cmp(&self.teams[b].name.to_lowercase()).then(a.cmp(b)));
        v
    }

    /// How `other` is related to `team`, or `None` if they're the same team or in different organizations.
    pub fn relation(&self, team: Id, other: Id) -> Option<Relation> {
        if team == other || !self.teams.contains_key(&team) || !self.teams.contains_key(&other) {
            return None;
        }
        let up = self.chain(team);
        let other_up = self.chain(other);
        if up.last() != other_up.last() {
            return None;
        }
        Some(if self.parent(team) == Some(other) {
            Relation::Parent
        } else if self.parent(other) == Some(team) {
            Relation::Child
        } else if self.parent(team).is_some() && self.parent(team) == self.parent(other) {
            Relation::Sibling
        } else if up.contains(&other) {
            Relation::Ancestor
        } else if other_up.contains(&team) {
            Relation::Descendant
        } else {
            Relation::Rest
        })
    }

    /// May `team` deal with `other` under `rule`: its own policy allows `other`'s relation, and no
    /// ceiling on `team` or above it keeps `other` out?
    pub fn allows(&self, team: Id, other: Id, rule: Rule) -> bool {
        let Some(rel) = self.relation(team, other) else { return false };
        if self.effective[&team].bits(rule) & rel.bit() == 0 {
            return false;
        }
        self.chain(team)
            .into_iter()
            .filter(|a| self.teams[a].policy.ceiling(rule))
            .all(|a| self.subtree(a).contains(&other))
    }

    /// Can members of any of `mine` see `team`'s name? Always for their own teams (P3).
    pub fn name_visible(&self, team: Id, mine: &HashSet<Id>) -> bool {
        mine.contains(&team) || mine.iter().any(|m| self.allows(team, *m, Rule::Name))
    }

    /// May a goal of `from` be shared with `to` (both teams' policies and ceilings)?
    pub fn may_share(&self, from: Id, to: Id) -> bool {
        self.allows(from, to, Rule::ShareOut) && self.allows(to, from, Rule::ShareIn)
    }

    /// Can someone in `mine`, who manages the teams in `managed`, see `team`'s name? As
    /// [`Forest::name_visible`], and also every team beneath one they manage, whatever its policy
    /// says: they act for it (principle 4).
    pub fn seen(&self, team: Id, mine: &HashSet<Id>, managed: &HashSet<Id>) -> bool {
        self.name_visible(team, mine) || self.chain(team).iter().any(|a| managed.contains(a))
    }

    /// Everyone who manages `team`: its own Managers and those of every team above it (principles 3, 4).
    /// `own` maps a team to its own Managers.
    pub fn managers(&self, team: Id, own: &HashMap<Id, HashSet<Id>>) -> HashSet<Id> {
        self.chain(team).iter().filter_map(|t| own.get(t)).flatten().copied().collect()
    }

    /// The teams whose Managers must accept moving `team` beneath `to` (`None`: no team above
    /// it), in this order: the team itself; the team it joins; and the largest organization it
    /// leaves, that is the highest team above it whose organization doesn't contain `to`. A
    /// Manager of an organization manages everything in it, so one Manager of that team speaks
    /// for every organization the move takes the team out of (principles 3, 4 and 7). Each team
    /// appears once.
    pub fn consents(&self, team: Id, to: Option<Id>) -> Vec<Id> {
        let mut out = vec![team];
        if let Some(q) = to.filter(|q| *q != team) {
            out.push(q);
        }
        let left = self
            .chain(team)
            .into_iter()
            .skip(1)
            .take_while(|a| !to.is_some_and(|q| self.subtree(*a).contains(&q)))
            .last();
        if let Some(l) = left.filter(|l| !out.contains(l)) {
            out.push(l);
        }
        out
    }

    /// The organization as someone in `mine` sees it (P3): teams they can't see are left out, and their
    /// visible descendants hang from the nearest visible ancestor. Returns (team, depth) in
    /// display order, for every organization containing one of `mine`.
    pub fn visible_outline(&self, mine: &HashSet<Id>) -> Vec<(Id, usize)> {
        self.outline_for(mine, &HashSet::new())
    }

    /// [`Forest::visible_outline`] for someone who also manages `managed` (principle 4).
    pub fn outline_for(&self, mine: &HashSet<Id>, managed: &HashSet<Id>) -> Vec<(Id, usize)> {
        let mut out = Vec::new();
        let mut roots: Vec<Id> = mine.iter().map(|m| self.root(*m)).collect();
        roots.sort_by(|a, b| self.teams[a].name.to_lowercase().cmp(&self.teams[b].name.to_lowercase()).then(a.cmp(b)));
        roots.dedup();
        for r in roots {
            self.outline_from(r, 0, mine, managed, &mut out);
        }
        out
    }

    fn outline_from(
        &self,
        id: Id,
        depth: usize,
        mine: &HashSet<Id>,
        managed: &HashSet<Id>,
        out: &mut Vec<(Id, usize)>,
    ) {
        let visible = self.seen(id, mine, managed);
        if visible {
            out.push((id, depth));
        }
        let next = if visible { depth + 1 } else { depth };
        for &c in self.children(id) {
            self.outline_from(c, next, mine, managed, out);
        }
    }

    /// "Acme › Platform › Infra", with teams `mine` can't see left out.
    pub fn path(&self, id: Id, mine: &HashSet<Id>) -> String {
        self.path_for(id, mine, &HashSet::new())
    }

    /// [`Forest::path`] for someone who also manages `managed` (principle 4).
    pub fn path_for(&self, id: Id, mine: &HashSet<Id>, managed: &HashSet<Id>) -> String {
        let mut names: Vec<&str> = self
            .chain(id)
            .into_iter()
            .filter(|t| *t == id || self.seen(*t, mine, managed))
            .map(|t| self.teams[&t].name.as_str())
            .collect();
        names.reverse();
        names.join(" › ")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn team(id: Id, name: &str, parent: Option<Id>) -> Team {
        Team { id, name: name.into(), parent, policy: Policy::default() }
    }

    //        1 Acme
    //       /      \
    //   2 Platform  3 Sales
    //    /     \        \
    //  4 Infra 5 Web    6 EMEA
    //    |
    //  7 SRE
    //  8 Other (a separate organization)
    fn forest() -> Forest {
        Forest::new([
            team(1, "Acme", None),
            team(2, "Platform", Some(1)),
            team(3, "Sales", Some(1)),
            team(4, "Infra", Some(2)),
            team(5, "Web", Some(2)),
            team(6, "EMEA", Some(3)),
            team(7, "SRE", Some(4)),
            team(8, "Other", None),
        ])
    }

    #[test]
    fn relations_from_each_side() {
        let f = forest();
        assert_eq!(f.relation(4, 2), Some(Relation::Parent));
        assert_eq!(f.relation(2, 4), Some(Relation::Child));
        assert_eq!(f.relation(4, 5), Some(Relation::Sibling));
        assert_eq!(f.relation(7, 1), Some(Relation::Ancestor));
        assert_eq!(f.relation(1, 7), Some(Relation::Descendant));
        assert_eq!(f.relation(4, 6), Some(Relation::Rest));
        assert_eq!(f.relation(4, 3), Some(Relation::Rest), "an uncle is the rest of the organization");
        assert_eq!(f.relation(4, 8), None, "different organizations are never related");
        assert_eq!(f.relation(4, 4), None);
        assert_eq!(f.relation(1, 8), None, "two roots are not siblings");
    }

    #[test]
    fn default_policy_opens_the_whole_tree_and_nothing_else() {
        let f = forest();
        for a in 1..=7 {
            for b in 1..=7 {
                assert_eq!(f.may_share(a, b), a != b, "{a} → {b}");
            }
            assert!(!f.may_share(a, 8) && !f.may_share(8, a));
        }
    }

    #[test]
    fn policies_name_relations() {
        let mut f = forest();
        f.teams.get_mut(&4).unwrap().policy.share_in = Relation::Parent.bit() | Relation::Child.bit();
        let f = Forest::new(f.teams.into_values());
        assert!(f.may_share(2, 4), "from its parent");
        assert!(f.may_share(7, 4), "from its child");
        assert!(!f.may_share(5, 4), "not from a sibling");
        assert!(!f.may_share(1, 4), "not from further above");
        assert!(f.may_share(4, 5), "its own sharing out is unaffected");
    }

    #[test]
    fn ceilings_bind_the_whole_subtree() {
        let mut f = forest();
        f.teams.get_mut(&2).unwrap().policy.ceil_share_out = true;
        let f = Forest::new(f.teams.into_values());
        assert!(f.may_share(7, 5), "inside Platform's subtree");
        assert!(f.may_share(7, 2));
        assert!(!f.may_share(7, 6), "SRE can't share outside Platform's subtree");
        assert!(!f.may_share(2, 1), "the ceiling binds Platform itself");
        assert!(f.may_share(3, 4), "it limits sharing out, not in");
        // A team beneath can't loosen it: even widening its own policy changes nothing.
        let mut g = f.clone();
        g.teams.get_mut(&7).unwrap().policy.share_out = WHOLE_ORG;
        let g = Forest::new(g.teams.into_values());
        assert!(!g.may_share(7, 6));
    }

    #[test]
    fn hidden_names_collapse_out_of_the_outline() {
        let mut f = forest();
        // Platform shows its name only to its parent and children.
        f.teams.get_mut(&2).unwrap().policy.name_visible = Relation::Parent.bit() | Relation::Child.bit();
        let f = Forest::new(f.teams.into_values());
        let mine = HashSet::from([6]); // EMEA
        let outline = f.visible_outline(&mine);
        let ids: Vec<Id> = outline.iter().map(|(t, _)| *t).collect();
        assert!(!ids.contains(&2), "EMEA can't see Platform");
        assert!(ids.contains(&4) && ids.contains(&5), "Platform's children still show");
        let depth = |t| outline.iter().find(|(i, _)| *i == t).unwrap().1;
        assert_eq!(depth(4), 1, "Infra hangs from Acme, the nearest visible ancestor");
        assert_eq!(f.path(7, &mine), "Acme › Infra › SRE");
        assert!(!ids.contains(&8), "other organizations never show");
        let mine = HashSet::from([4]);
        assert!(f.visible_outline(&mine).iter().any(|(t, _)| *t == 2), "Infra sees its parent");
    }

    #[test]
    fn inherited_rows_follow_the_team_above_all_the_way_up() {
        let mut f = forest();
        // Acme: siblings may not share with us.
        let acme = &mut f.teams.get_mut(&1).unwrap().policy;
        acme.share_in = WHOLE_ORG & !Relation::Sibling.bit();
        // Platform inherits everything; Infra inherits the siblings row only.
        let p = &mut f.teams.get_mut(&2).unwrap().policy;
        (p.inherit_rows, p.share_in) = (WHOLE_ORG, 0);
        let i = &mut f.teams.get_mut(&4).unwrap().policy;
        (i.inherit_rows, i.share_in) = (Relation::Sibling.bit(), WHOLE_ORG);
        let f = Forest::new(f.teams.into_values());
        assert!(!f.may_share(3, 2), "Platform inherits Acme's 'no shares from siblings'");
        assert!(f.may_share(1, 2), "and the rest of Acme's rows, not its own stored zeros");
        assert!(!f.may_share(5, 4), "Infra inherits the siblings row through Platform");
        assert!(f.may_share(2, 4), "its own rows stay its own");
        // A team with no parent has nothing to inherit: its own values apply.
        let mut g = forest();
        let o = &mut g.teams.get_mut(&8).unwrap().policy;
        (o.inherit_rows, o.name_visible) = (WHOLE_ORG, 0);
        let g = Forest::new(g.teams.into_values());
        assert_eq!(g.effective(8).unwrap().name_visible, 0);
    }

    #[test]
    fn inheriting_never_loosens_a_limit_above() {
        let mut f = forest();
        f.teams.get_mut(&2).unwrap().policy.ceil_share_out = true;
        let sre = &mut f.teams.get_mut(&7).unwrap().policy;
        (sre.inherit_rows, sre.share_out) = (0, WHOLE_ORG);
        let f = Forest::new(f.teams.into_values());
        assert!(!f.may_share(7, 6), "Platform's limit holds whatever SRE's rows say");
    }

    #[test]
    fn names_under_a_ceiling_stay_inside() {
        let mut f = forest();
        f.teams.get_mut(&2).unwrap().policy.ceil_names = true;
        let f = Forest::new(f.teams.into_values());
        assert!(!f.name_visible(4, &HashSet::from([6])), "Infra's name stays inside Platform");
        assert!(f.name_visible(4, &HashSet::from([5])));
        assert!(!f.name_visible(2, &HashSet::from([3])), "Platform itself too");
        assert!(f.name_visible(2, &HashSet::from([2])), "your own team is always visible");
    }

    #[test]
    fn managers_above_manage_everything_beneath() {
        let f = forest();
        let own = HashMap::from([(1, HashSet::from([100])), (4, HashSet::from([400, 401]))]);
        assert_eq!(f.managers(7, &own), HashSet::from([100, 400, 401]), "SRE: Infra's and Acme's");
        assert_eq!(f.managers(5, &own), HashSet::from([100]), "Web: only Acme's");
        assert!(f.managers(8, &own).is_empty(), "another organization: none");
    }

    #[test]
    fn moves_need_the_organizations_they_leave_and_join() {
        let f = forest();
        // Infra (in Platform, in Acme) to beneath Web: it stays in both organizations.
        assert_eq!(f.consents(4, Some(5)), vec![4, 5]);
        // Infra to beneath Sales: it leaves Platform's organization, stays in Acme's.
        assert_eq!(f.consents(4, Some(3)), vec![4, 3, 2]);
        // Infra to another organization, or to none: it leaves Acme's, which holds Platform's.
        assert_eq!(f.consents(4, Some(8)), vec![4, 8, 1]);
        assert_eq!(f.consents(4, None), vec![4, 1]);
        // A team at the top leaves nothing when it joins one.
        assert_eq!(f.consents(8, Some(1)), vec![8, 1]);
        // Limits play no part: they govern sharing and names only.
        let mut g = forest();
        g.teams.get_mut(&2).unwrap().policy.ceil_share_out = true;
        let g = Forest::new(g.teams.into_values());
        assert_eq!(g.consents(4, Some(5)), vec![4, 5]);
    }

    #[test]
    fn managers_see_every_name_beneath_them() {
        let mut f = forest();
        let p = &mut f.teams.get_mut(&4).unwrap().policy;
        (p.inherit_rows, p.name_visible) = (0, 0);
        let f = Forest::new(f.teams.into_values());
        let mine = HashSet::from([1]);
        assert!(!f.name_visible(4, &mine), "Infra hides its name");
        assert!(f.seen(4, &mine, &HashSet::from([1])), "but Acme's Managers act for it");
        assert!(f.seen(7, &mine, &HashSet::from([2])), "and so do Platform's, for SRE too");
        assert!(f.outline_for(&mine, &HashSet::from([1])).iter().any(|(t, _)| *t == 4));
        assert!(!f.visible_outline(&mine).iter().any(|(t, _)| *t == 4));
    }
}
