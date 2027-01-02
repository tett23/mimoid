//! Paths through all transitions of `formal/HaskellThreads.tla`, for the harness in `after.c`.
//!
//! What a thread does and what the program must do then come from the graph that TLC writes. Only
//! the value of a `readMVar` is worked out here, because no variable of the model has it, and the
//! answer in `threads.c` of a thread that gave its turn away at a safepoint.

use super::value::Value;
use std::collections::{HashMap, HashSet, VecDeque};
use std::fmt::Write as _;
use std::io::BufRead;

/// The variables that this module reads, in the order in which a state has them.
const VARIABLES: [&str; 18] = [
    "now", "queue", "place", "answer", "token", "left", "wait", "wakes", "evals", "thunk", "full",
    "readers", "takes", "puts", "got", "served", "ended", "switches",
];

/// A state is the numbers of its values in `Graph::values`, for each of `VARIABLES`.
type State = [u32; VARIABLES.len()];

/// The graph of the reachable states.
pub struct Graph {
    values: Vec<Value>,
    states: Vec<State>,
    /// The transitions from each state: the number of the action, and the state after it.
    next: Vec<Vec<(u8, u32)>>,
    actions: Vec<String>,
    start: u32,
}

/// A transition with what its thread does.
#[derive(Debug, Clone, Copy)]
struct Step {
    action: u8,
    to: u32,
    thread: i64,
    /// What the harness tells a thread that asks, or -1.
    op: i64,
}

/// Where a step is complete. `after.c` has the same numbers.
#[derive(Debug, Clone, Copy)]
enum DoneAt {
    Query,
    Turn,
    Token,
    Registered,
    Unpark,
    Idle,
    Exit,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Counts {
    pub states: usize,
    /// The transitions of the graph, without those of a program that has ended.
    pub transitions: usize,
    pub paths: usize,
    pub steps: usize,
}

/// Paths through the steps of a graph.
pub struct Plan {
    /// The steps from each state.
    steps: Vec<Vec<Step>>,
    /// Each step is its state, and its number among the steps of the state.
    pub paths: Vec<Vec<(u32, u32)>>,
}

/// A view of one state.
struct View<'a> {
    graph: &'a Graph,
    state: &'a State,
}

impl<'a> View<'a> {
    fn var(&self, name: &str) -> &'a Value {
        let i = VARIABLES.iter().position(|v| *v == name).expect(name);
        &self.graph.values[self.state[i] as usize]
    }
    /// What the variable has for the thread, `MVar` or thunk `i`, from 1.
    fn of(&self, name: &str, i: i64) -> &'a Value {
        &self.var(name).items()[usize::try_from(i).unwrap() - 1]
    }
    fn now(&self) -> i64 {
        self.var("now").int()
    }
    fn wait(&self, t: i64, field: &str) -> &'a Value {
        self.of("wait", t).field(field)
    }
    fn same(&self, other: &Self, name: &str) -> bool {
        self.var(name) == other.var(name)
    }
    fn is_full(&self, m: i64) -> bool {
        number(self.of("full", m)) != 0
    }
}

/// An operation of the model as the value that Drive.hs puts, and 0 for none.
fn number(op: &Value) -> i64 {
    op.items()[0].int() * 16 + op.items()[1].int()
}

impl Graph {
    /// Reads what `tlc -dump dot,actionlabels` writes.
    pub fn read(text: impl BufRead) -> Result<Self, String> {
        let mut graph = Self {
            values: Vec::new(),
            states: Vec::new(),
            next: Vec::new(),
            actions: Vec::new(),
            start: 0,
        };
        let mut started = false;
        let mut ids: HashMap<i64, u32> = HashMap::new();
        let mut known: HashMap<String, u32> = HashMap::new();
        // Both kinds of lines start with the name of a state. TLC writes a state before its
        // transitions, but the state that one leads to can come later.
        let mut edges: Vec<(i64, i64, u8)> = Vec::new();
        for line in text.lines() {
            let line = line.map_err(|e| format!("cannot read the graph: {e}"))?;
            let Some((id, rest)) =
                (line.split_once(' ')).and_then(|(id, rest)| Some((id.parse::<i64>().ok()?, rest)))
            else {
                continue;
            };
            if let Some(rest) = rest.strip_prefix("-> ") {
                // The step that changes nothing is in no action, and has no label.
                let Some((to, label)) = rest.split_once(" [label=\"") else {
                    continue;
                };
                let action = label.split('"').next().unwrap_or_default();
                if action == "Stops" {
                    continue;
                }
                let known = graph.actions.iter().position(|a| a == action);
                let action = known.unwrap_or_else(|| {
                    graph.actions.push(action.to_owned());
                    graph.actions.len() - 1
                });
                let to = to.parse().map_err(|_| format!("no state `{to}`"))?;
                edges.push((id, to, u8::try_from(action).unwrap()));
            } else if let Some(rest) = rest.strip_prefix("[label=\"") {
                let first = rest.contains("style = filled");
                if ids.contains_key(&id) {
                    continue;
                }
                let n = u32::try_from(graph.states.len()).unwrap();
                ids.insert(id, n);
                if first {
                    graph.start = n;
                    started = true;
                }
                let end = label_end(rest);
                let state = graph.state(&rest[..end], &mut known)?;
                graph.states.push(state);
            }
        }
        if !started {
            return Err("the graph has no initial state".to_owned());
        }
        graph.next = vec![Vec::new(); graph.states.len()];
        for (from, to, action) in edges {
            let find = |s: i64| {
                ids.get(&s)
                    .copied()
                    .ok_or(format!("the graph has no state {s}"))
            };
            let (from, to) = (find(from)?, find(to)?);
            graph.next[from as usize].push((action, to));
        }
        Ok(graph)
    }

    fn state(&mut self, label: &str, known: &mut HashMap<String, u32>) -> Result<State, String> {
        let mut state = [u32::MAX; VARIABLES.len()];
        for part in label.split("/\\\\ ").skip(1) {
            let (name, value) = part
                .split_once(" = ")
                .ok_or(format!("no value in `{part}`"))?;
            let Some(i) = VARIABLES.iter().position(|v| *v == name) else {
                continue;
            };
            let value = value.trim_end_matches("\\n");
            state[i] = match known.get(value) {
                Some(n) => *n,
                None => {
                    let text = value.replace("\\\"", "\"").replace("\\n", " ");
                    self.values.push(Value::parse(&text)?);
                    let n = u32::try_from(self.values.len()).unwrap() - 1;
                    known.insert(value.to_owned(), n);
                    n
                }
            };
        }
        match state.iter().position(|n| *n == u32::MAX) {
            Some(i) => Err(format!("a state has no variable {}", VARIABLES[i])),
            None => Ok(state),
        }
    }

    fn view(&self, n: u32) -> View<'_> {
        View {
            graph: self,
            state: &self.states[n as usize],
        }
    }

    fn size(&self, name: &str) -> i64 {
        i64::try_from(self.view(self.start).var(name).items().len()).unwrap()
    }

    /// The transition with its thread. An action on several thunks or `MVar`s can give the same
    /// state for each, and then all of them are steps.
    fn steps(&self, from: u32, action: u8, to: u32) -> Result<Vec<Step>, String> {
        let (x, y) = (self.view(from), self.view(to));
        let (mvars, thunks) = (1..=self.size("full"), 1..=self.size("thunk"));
        let t = x.now();
        let name = self.actions[action as usize].as_str();
        let one = |op: i64| vec![(t, op)];
        let on = |kind: i64, at: i64| kind + 16 * at;
        let put = || 256 * (t * 16 + x.of("left", t).int());
        let found: Vec<(i64, i64)> = match name {
            "SystemReturns" => (1..=self.size("place"))
                .filter(|t| {
                    x.of("place", *t).str() == "system" && y.of("place", *t).str() != "system"
                })
                .map(|t| (t, -1))
                .collect(),
            "Ends" | "Evaluated" => one(0),
            "Yield" => one(1),
            "CallSystem" => one(2),
            "Take" => (mvars.filter(|m| x.of("takes", *m) != y.of("takes", *m)))
                .map(|m| (t, on(3, m)))
                .collect(),
            "Put" => (mvars.filter(|m| x.of("puts", *m) != y.of("puts", *m)))
                .map(|m| (t, on(4, m) + put()))
                .collect(),
            "Read" if x.same(&y, "readers") => mvars
                .filter(|m| x.is_full(*m))
                .map(|m| (t, on(5, m)))
                .collect(),
            "Read" => (mvars.filter(|m| x.of("readers", *m) != y.of("readers", *m)))
                .map(|m| (t, on(5, m)))
                .collect(),
            "SwitchSeen" => {
                let at = y.wait(t, "at").int();
                match y.wait(t, "kind").str() {
                    "take" => one(on(3, at)),
                    "put" => one(on(4, at) + put()),
                    _ => one(on(5, at)),
                }
            }
            "Force" if y.wait(t, "kind").str() == "force" => one(on(6, y.wait(t, "at").int())),
            "Force" if x.same(&y, "thunk") => (thunks
                .filter(|k| x.of("thunk", *k).str() == "done"))
            .map(|k| (t, on(6, k)))
            .collect(),
            "Force" => (thunks.filter(|k| x.of("thunk", *k) != y.of("thunk", *k)))
                .map(|k| (t, on(6, k)))
                .collect(),
            "SwitchBetween" if x.wait(t, "kind").str() == "none" => one(7),
            "SwitchBetween" | "SwitchParks" | "Wake" | "Again" | "Await" | "Park" | "Look" => {
                one(-1)
            }
            _ => {
                return Err(format!(
                    "the harness does not know the action {name} of the model"
                ));
            }
        };
        if found.is_empty() {
            return Err(format!("no thread does {name}"));
        }
        Ok(found
            .into_iter()
            .map(|(thread, op)| Step {
                action,
                to,
                thread,
                op,
            })
            .collect())
    }

    fn done_at(&self, from: u32, s: &Step) -> DoneAt {
        let (x, y) = (self.view(from), self.view(s.to));
        let name = self.actions[s.action as usize].as_str();
        if y.var("ended").str() != "no" {
            DoneAt::Exit
        } else if y.now() == 0 {
            DoneAt::Idle
        } else if y.now() != s.thread || name == "SystemReturns" || name == "Yield" {
            DoneAt::Turn
        } else if !y.var("wakes").items().is_empty() {
            DoneAt::Unpark
        } else if y.wait(s.thread, "kind").str() == "none" {
            DoneAt::Query
        } else if matches!(name, "Take" | "Put" | "Read" | "Again") {
            DoneAt::Registered
        } else if !x.same(&y, "token") {
            DoneAt::Token
        } else {
            DoneAt::Turn
        }
    }

    /// Paths that each start in the initial state, and together have every step.
    pub fn plan(&self) -> Result<Plan, String> {
        let steps: Vec<Vec<Step>> = (0..)
            .zip(&self.next)
            .map(|(from, next)| {
                let all = next
                    .iter()
                    .map(|(action, to)| self.steps(from, *action, *to));
                all.collect::<Result<Vec<_>, _>>().map(|s| s.concat())
            })
            .collect::<Result<_, _>>()?;
        let paths = self.cover(&steps);
        Ok(Plan { steps, paths })
    }

    /// Writes the paths to `out`, in the form that `after.c` reads. It is an error when they do not
    /// have every step of the graph.
    pub fn write(&self, plan: &Plan, out: &mut String) -> Result<Counts, String> {
        let transitions: usize = self.next.iter().map(Vec::len).sum();
        if transitions == 0 {
            return Err("the graph has no transition".to_owned());
        }
        let all: usize = plan.steps.iter().map(Vec::len).sum();
        let gone: HashSet<&(u32, u32)> = plan.paths.iter().flatten().collect();
        if gone.len() != all {
            return Err(format!(
                "the paths have {} of the {all} steps of the graph",
                gone.len()
            ));
        }
        let (n, ms, ks) = (self.size("place"), self.size("full"), self.size("thunk"));
        writeln!(out, "{} {n} {ms} {ks}", plan.paths.len()).unwrap();
        let mut total = 0;
        for path in &plan.paths {
            total += path.len();
            let mut memory = Memory::new(n);
            writeln!(out, "{}", path.len()).unwrap();
            self.write_state(out, self.start, &memory);
            for (from, i) in path {
                let s = &plan.steps[*from as usize][*i as usize];
                memory.follow(self, *from, s);
                let name = &self.actions[s.action as usize];
                write!(
                    out,
                    "{name} {} {} {} ",
                    s.thread,
                    s.op,
                    self.done_at(*from, s) as u8
                )
                .unwrap();
                self.write_state(out, s.to, &memory);
            }
        }
        // The harness reads the file as one string of C.
        out.push('\0');
        Ok(Counts {
            states: self.states.len(),
            transitions,
            paths: plan.paths.len(),
            steps: total,
        })
    }

    /// A path goes the shortest way to a state with a new step, and then along new steps.
    fn cover(&self, steps: &[Vec<Step>]) -> Vec<Vec<(u32, u32)>> {
        let mut back: Vec<Option<(u32, u32)>> = vec![None; steps.len()];
        let mut seen = vec![false; steps.len()];
        let mut order = Vec::new();
        let mut queue = VecDeque::from([self.start]);
        seen[self.start as usize] = true;
        while let Some(u) = queue.pop_front() {
            order.push(u);
            for (i, s) in (0..).zip(&steps[u as usize]) {
                if !seen[s.to as usize] {
                    seen[s.to as usize] = true;
                    back[s.to as usize] = Some((u, i));
                    queue.push_back(s.to);
                }
            }
        }
        let mut left: Vec<u32> = steps
            .iter()
            .map(|s| u32::try_from(s.len()).unwrap())
            .collect();
        let mut paths = Vec::new();
        for start in order {
            while left[start as usize] > 0 {
                let mut path = Vec::new();
                let mut u = start;
                while let Some((from, i)) = back[u as usize] {
                    path.push((from, i));
                    u = from;
                }
                path.reverse();
                u = start;
                while left[u as usize] > 0 {
                    left[u as usize] -= 1;
                    let i = left[u as usize];
                    path.push((u, i));
                    u = steps[u as usize][i as usize].to;
                }
                paths.push(path);
            }
        }
        paths
    }

    fn write_state(&self, out: &mut String, n: u32, memory: &Memory) {
        let s = self.view(n);
        let threads = 1..=self.size("place");
        write!(out, "{} {}", s.now(), s.var("queue").items().len()).unwrap();
        let mut add = |i: i64| write!(out, " {i}").unwrap();
        s.var("queue").items().iter().for_each(|t| add(t.int()));
        for t in threads.clone() {
            add(match s.of("place", t).str() {
                "run" => 0,
                "queue" => 1,
                "system" => 2,
                "park" => 3,
                "thunk" => 4,
                _ => 9,
            });
        }
        for t in threads.clone() {
            let waits_for_thunk = s.wait(t, "kind").str() == "force";
            add(match s.of("answer", t).str() {
                _ if memory.switched[usize::try_from(t).unwrap()] => 0,
                "go" => i64::from(waits_for_thunk),
                "blocked" => -1,
                _ => 0,
            });
        }
        threads
            .clone()
            .for_each(|t| add(i64::from(s.of("token", t).is_true())));
        for t in threads.clone() {
            add(s.of("evals", t).items().last().map_or(0, Value::int));
        }
        threads.for_each(|t| add(memory.result[usize::try_from(t).unwrap()]));
        s.var("full").items().iter().for_each(|v| add(number(v)));
        out.push('\n');
    }
}

/// What a path has to remember, because no variable of the model has it. The index is the thread.
struct Memory {
    /// What the last operation gives.
    result: Vec<i64>,
    /// Whether the last wait of the thread was at a safepoint.
    switched: Vec<bool>,
    /// What the reads get that an operation has served.
    read: HashMap<i64, i64>,
}

impl Memory {
    fn new(threads: i64) -> Self {
        let n = usize::try_from(threads).unwrap() + 1;
        Self {
            result: vec![0; n],
            switched: vec![false; n],
            read: HashMap::new(),
        }
    }

    fn follow(&mut self, graph: &Graph, from: u32, s: &Step) {
        let (x, y, t) = (graph.view(from), graph.view(s.to), s.thread);
        let name = graph.actions[s.action as usize].as_str();
        let i = usize::try_from(t).unwrap();
        self.switched[i] = name.starts_with("Switch");
        let again = name == "Again";
        let (kind, m) = match (name, again) {
            (_, true) => (x.wait(t, "kind").str(), x.wait(t, "at").int()),
            ("Take", _) => ("take", s.op / 16 % 16),
            ("Put", _) => ("put", s.op / 16 % 16),
            ("Read", _) => ("read", s.op / 16 % 16),
            _ => ("", 0),
        };
        let starts_thunk = !x.same(&y, "thunk");
        self.result[i] = match name {
            "Force" | "Look" => i64::from(!starts_thunk),
            "Await" if y.wait(t, "kind").str() == "none" => {
                let op = x.wait(t, "op");
                match x.wait(t, "kind").str() {
                    _ if !x.var("served").items().contains(op) => -1,
                    "put" => 1,
                    "read" => self.read[&number(op)],
                    _ => {
                        let got = x.var("got").items().iter().find(|g| g.items()[0] == *op);
                        number(&got.expect("a served take has a value").items()[1])
                    }
                }
            }
            "Yield" | "CallSystem" | "Evaluated" => 1,
            "SwitchBetween" if s.op >= 0 => 1,
            _ if matches!(kind, "take" | "read") && x.is_full(m) => number(x.of("full", m)),
            _ if kind == "put" => 1,
            _ => self.result[i],
        };
        if kind == "put" && !x.is_full(m) {
            let value = if again {
                number(x.wait(t, "op"))
            } else {
                s.op / 256
            };
            for op in x.of("readers", m).items() {
                self.read.insert(number(op), value);
            }
        }
    }
}

/// Where the text of a label ends: at the first quote without a backslash.
fn label_end(text: &str) -> usize {
    let bytes = text.as_bytes();
    (0..bytes.len())
        .find(|i| bytes[*i] == b'"' && (*i == 0 || bytes[i - 1] != b'\\'))
        .unwrap_or(text.len())
}
