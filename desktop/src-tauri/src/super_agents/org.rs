//! Org chart (plan §10): one boss per agent (`None` = the user), no cycles, at most `MAX_DEPTH` levels,
//! and who may write to whom (boss, reports and siblings directly; anyone else via the shortest route).
use super::MAX_DEPTH;
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet, VecDeque};

#[derive(Clone, Debug)]
pub struct Node { pub id: String, pub name: String, pub boss: Option<String>, pub state: String }

pub struct Org { pub nodes: Vec<Node> }

impl Org {
    pub fn load(c: &rusqlite::Connection) -> rusqlite::Result<Self> {
        let mut statement = c.prepare("SELECT id, name, reports_to, state FROM agents WHERE deleted_at IS NULL ORDER BY position, created_at")?;
        let nodes = statement.query_map([], |r| Ok(Node { id: r.get(0)?, name: r.get(1)?, boss: r.get(2)?, state: r.get(3)? }))?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(Self { nodes })
    }

    pub fn get(&self, id: &str) -> Option<&Node> { self.nodes.iter().find(|n| n.id == id) }

    pub fn boss(&self, id: &str) -> Option<&str> { self.get(id).and_then(|n| n.boss.as_deref()) }

    pub fn reports(&self, id: &str) -> Vec<&Node> { self.nodes.iter().filter(|n| n.boss.as_deref() == Some(id)).collect() }

    /// Level of an agent: 1 directly under the user. A broken chain stops instead of looping.
    pub fn depth(&self, id: &str) -> usize {
        let (mut level, mut current) = (0, self.get(id));
        while let Some(node) = current {
            level += 1;
            if level > self.nodes.len() { break; }
            current = node.boss.as_deref().and_then(|b| self.get(b));
        }
        level
    }

    /// The agent and everyone below it.
    pub fn branch(&self, id: &str) -> HashSet<String> {
        let mut out = HashSet::from([id.to_string()]);
        let mut grew = true;
        while grew {
            grew = false;
            for n in &self.nodes {
                if n.boss.as_ref().is_some_and(|b| out.contains(b)) && out.insert(n.id.clone()) { grew = true; }
            }
        }
        out
    }

    /// Levels below the agent (0 without reports).
    pub fn height(&self, id: &str) -> usize {
        fn walk(org: &Org, id: &str, seen: &mut HashSet<String>) -> usize {
            if !seen.insert(id.into()) { return 0; }
            org.reports(id).iter().map(|r| 1 + walk(org, &r.id, seen)).max().unwrap_or(0)
        }
        walk(self, id, &mut HashSet::new())
    }

    /// Why `boss` cannot become the boss of `id` (`None` for a new agent), if it cannot.
    pub fn boss_problem(&self, id: Option<&str>, boss: &str) -> Option<&'static str> {
        if let Some(id) = id { if self.branch(id).contains(boss) { return Some("own_branch"); } }
        let height = id.map_or(0, |id| self.height(id));
        (self.depth(boss) + 1 + height > MAX_DEPTH).then_some("too_deep")
    }

    /// Validates a boss change; `agent_cycle` / `agent_depth` as the UI shows them.
    pub fn check_boss(&self, id: Option<&str>, boss: Option<&str>) -> Result<(), String> {
        let Some(boss) = boss else { return Ok(()) };
        if self.get(boss).is_none() { return Err("agent_not_found".into()); }
        match self.boss_problem(id, boss) {
            Some("own_branch") => Err("agent_cycle".into()),
            Some(_) => Err("agent_depth".into()),
            None => Ok(()),
        }
    }

    pub fn boss_options(&self, id: &str) -> Vec<Value> {
        let mut out = vec![json!({"id":null,"name":"Tu","disabled":null})];
        out.extend(self.nodes.iter().filter(|n| n.id != id).map(|n| json!({"id":n.id,"name":n.name,"disabled":self.boss_problem(Some(id), &n.id)})));
        out
    }

    pub fn tree(&self) -> Value {
        json!({"nodes":self.nodes.iter().map(|n| json!({"id":n.id,"reports_to":n.boss,"depth":self.depth(&n.id)})).collect::<Vec<_>>(),"max_depth":MAX_DEPTH})
    }

    /// Boss, reports and siblings (same boss, the user included) can write to each other directly.
    pub fn direct(&self, a: &str, b: &str) -> bool {
        let (Some(x), Some(y)) = (self.get(a), self.get(b)) else { return false };
        a != b && (x.boss.as_deref() == Some(b) || y.boss.as_deref() == Some(a) || x.boss == y.boss)
    }

    fn neighbours(&self, id: &str) -> Vec<&str> {
        self.nodes.iter().filter(|n| self.direct(id, &n.id)).map(|n| n.id.as_str()).collect()
    }

    /// Agents in between on the shortest route (empty = direct). Never routes through the user.
    pub fn route(&self, from: &str, to: &str) -> Result<Vec<String>, String> {
        if self.get(from).is_none() || self.get(to).is_none() { return Err("agent_not_found".into()); }
        if from == to { return Ok(vec![]); }
        let mut previous: HashMap<&str, &str> = HashMap::new();
        let mut queue = VecDeque::from([from]);
        let mut seen = HashSet::from([from]);
        while let Some(current) = queue.pop_front() {
            if current == to {
                let mut path = vec![];
                let mut step = previous[to];
                while step != from { path.push(step.to_string()); step = previous[step]; }
                path.reverse();
                return Ok(path);
            }
            for next in self.neighbours(current) {
                if seen.insert(next) { previous.insert(next, current); queue.push_back(next); }
            }
        }
        Err("no_route".into())
    }

    /// Whether `boss` is above `id` (any level).
    pub fn is_above(&self, boss: &str, id: &str) -> bool { boss != id && self.branch(boss).contains(id) }
}
