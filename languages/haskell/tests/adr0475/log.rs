//! The log of a run, as a sequence of events for `formal/HaskellThreadsTrace.tla`.

use super::map::{Map, UNCHANGED};
use std::collections::{HashMap, HashSet};
use std::fmt::Write as _;

/// The kind of `takeMVar` in Drive.hs.
const TAKE: i64 = 3;

/// How many threads, `MVar`s and thunks Drive.hs has, and how many operations each thread starts.
#[derive(Debug, Clone, Copy)]
pub struct Sizes {
    pub threads: usize,
    pub mvars: usize,
    pub thunks: usize,
    pub ops: usize,
}

/// The events of a log.
pub struct Events {
    /// Whether the log has what the threads are told to do.
    pub asked: bool,
    pub sizes: Sizes,
    pub events: Vec<String>,
    /// For each event, its line from 1.
    pub lines: Vec<usize>,
    /// The line where the log comes to a function that the model does not have.
    pub stopped: Option<(usize, String)>,
}

/// The state of `threads.c` in a line.
struct Snapshot<'a> {
    now: usize,
    queue: Vec<usize>,
    /// The place, the token and the answer of each thread that has not ended.
    threads: HashMap<usize, (&'a str, bool, i64)>,
}

impl<'a> Snapshot<'a> {
    fn read(words: &[&'a str]) -> Option<Self> {
        let [_, _, _, now, queue, threads] = words else {
            return None;
        };
        let parts = |s: &'a str| s.split(',').filter(|p| !p.is_empty());
        Some(Self {
            now: now.parse().ok()?,
            queue: parts(queue)
                .map(|q| q.parse().ok())
                .collect::<Option<_>>()?,
            threads: parts(threads)
                .map(|t| {
                    let part: Vec<&str> = t.split(':').collect();
                    let [number, place, token, answer] = part[..] else {
                        return None;
                    };
                    Some((
                        number.parse().ok()?,
                        (place, token != "0", answer.parse().ok()?),
                    ))
                })
                .collect::<Option<_>>()?,
        })
    }

    fn place(&self, t: usize) -> &'a str {
        self.threads.get(&t).map_or("done", |(place, _, _)| place)
    }

    /// `gave` has the function in which each thread gave its turn away.
    fn show(&self, threads: usize, gave: &HashMap<usize, &str>) -> String {
        let each = |f: &dyn Fn(usize) -> String| {
            format!(
                "<<{}>>",
                (1..=threads).map(f).collect::<Vec<_>>().join(", ")
            )
        };
        let queue: Vec<String> = self.queue.iter().map(usize::to_string).collect();
        let answer = |t: usize| {
            let answer = self.threads.get(&t).map_or(0, |(_, _, answer)| *answer);
            let word = match (gave.get(&t), answer) {
                (Some(&"rt_safepoint"), 0) => "any",
                (Some(&"t_wait_for_thunk"), 0) => "cycle",
                (Some(&"t_wait_for_thunk"), 1) | (_, 0) => "go",
                (_, -1) => "blocked",
                _ => "unknown",
            };
            format!("\"{word}\"")
        };
        format!(
            "{}, <<{}>>, {}, {}, {}",
            self.now,
            queue.join(", "),
            each(&|t| format!("\"{}\"", self.place(t))),
            each(&|t| {
                let token = self.threads.get(&t).is_some_and(|(_, token, _)| *token);
                token.to_string().to_uppercase()
            }),
            each(&answer),
        )
    }
}

impl Events {
    /// The events of the first `limit` lines of `text`. Without `sizes`, the program is not
    /// Drive.hs.
    pub fn read(text: &str, map: &Map, sizes: Option<Sizes>, limit: usize) -> Result<Self, String> {
        let lines: Vec<Vec<&str>> = text
            .lines()
            .take(limit)
            .map(|l| l.split(' ').collect())
            .collect();
        let bad = |nr: usize| {
            format!(
                "line {nr} of the log is not one of the harness: `{}`",
                lines[nr - 1].join(" ")
            )
        };
        let snapshots: Vec<Option<Snapshot>> = lines.iter().map(|l| Snapshot::read(l)).collect();
        let asked = sizes.is_some();
        let sizes = sizes.unwrap_or_else(|| {
            let threads = snapshots.iter().flatten().flat_map(|s| s.threads.keys());
            Sizes {
                threads: threads.copied().max().unwrap_or(1),
                mvars: 1,
                thunks: 1,
                ops: lines.len() + 1,
            }
        });
        let mut log = Self {
            asked,
            sizes,
            events: Vec::new(),
            lines: Vec::new(),
            stopped: None,
        };
        let mut gave: HashMap<usize, &str> = HashMap::new();
        let (mut waits, mut in_system) = (HashSet::new(), HashSet::new());
        let (mut had_token, mut shown) = (HashMap::new(), String::new());
        let mut left = vec![sizes.ops; sizes.threads + 1];
        let mut last = vec![(0_i64, 0_usize); sizes.threads + 1];
        let mut top = "0";
        for (i, words) in lines.iter().enumerate() {
            let nr = i + 1;
            let t: usize = words
                .get(2)
                .and_then(|t| t.parse().ok())
                .ok_or_else(|| bad(nr))?;
            let mut add = |event: String| {
                log.events.push(format!("<<{event}>>"));
                log.lines.push(nr);
            };
            let Some(s) = &snapshots[i] else {
                let n: Vec<i64> = words[3..]
                    .iter()
                    .map(|w| w.parse().ok())
                    .collect::<Option<_>>()
                    .ok_or_else(|| bad(nr))?;
                match (words[0], &n[..]) {
                    ("Q", [kind, at]) => {
                        add(format!("\"told\", {t}, {kind}, {at}, {top}"));
                        last[t] = (*kind, left[t]);
                        if *kind != 0 {
                            left[t] -= 1;
                        } else if t == 1 && top == "0" {
                            break;
                        }
                    }
                    ("R", [_, result, full @ ..]) => {
                        top = words[3];
                        let (kind, op) = last[t];
                        let value = if kind == TAKE { (*result).max(1) } else { 0 };
                        let full: Vec<String> = full.iter().map(i64::to_string).collect();
                        add(format!(
                            "\"asks\", {t}, {top}, <<{}>>, {op}, {value}",
                            full.join(", ")
                        ));
                    }
                    _ => return Err(bad(nr)),
                }
                continue;
            };
            let (waits_now, function) = (words[0] == "W", words[1]);
            let place = s.place(t);
            let Some(model) = map.get(&("function".to_owned(), function.to_owned())) else {
                return Err(format!(
                    "line {nr}: the map does not have the function {function}"
                ));
            };
            if model == "-" {
                log.stopped = Some((nr, function.to_owned()));
                break;
            }
            if waits_now {
                gave.insert(t, function);
            }
            let waited = if waits_now {
                !waits.insert(t)
            } else {
                waits.remove(&t)
            };
            let alone = s.threads.len() == 1 && s.now == t;
            let token = had_token.get(&t) == Some(&true);
            had_token = s
                .threads
                .iter()
                .map(|(t, (_, token, _))| (*t, *token))
                .collect();
            let calls =
                function == "t_enter_system" || (function == "t_delay" && place == "system");
            let name = match function {
                // The only thread keeps the turn. In the model it calls the system all the same.
                _ if calls && alone => {
                    if asked {
                        in_system.insert(t);
                    }
                    continue;
                }
                _ if calls && in_system.insert(t) => "calls",
                _ if in_system.contains(&t) && place != "system" => {
                    in_system.remove(&t);
                    "returns"
                }
                "rt_safepoint" if waits_now => "rt_safepoint",
                "t_run" if !s.threads.contains_key(&t) => "ends",
                "t_fork" => "forks",
                "t_unpark" => "unparks",
                _ if waited => "state",
                "t_park" if !waits_now && token => "token",
                "t_park" => "parks",
                "t_yield" if !alone => "yields",
                "t_wait_for_thunk" => "thunk",
                _ => "state",
            };
            let name = if asked && !["returns", "rt_safepoint"].contains(&name) {
                "state"
            } else {
                name
            };
            let state = s.show(sizes.threads, &gave);
            if model == UNCHANGED && state == shown {
                continue;
            }
            add(format!("\"{name}\", {t}, {state}"));
            shown = state;
        }
        if log.events.is_empty() {
            return Err("the log is empty".to_owned());
        }
        Ok(log)
    }

    /// The module `Log`.
    pub fn module(&self) -> String {
        format!(
            "---- MODULE Log ----\nEXTENDS Integers\nLog == <<\n{}\n>>\n====\n",
            self.events.join(",\n")
        )
    }

    /// The settings of `HaskellThreadsTrace` for this log.
    pub fn config(&self) -> String {
        let set = |n: usize| {
            format!(
                "{{{}}}",
                (1..=n)
                    .map(|i| i.to_string())
                    .collect::<Vec<_>>()
                    .join(", ")
            )
        };
        let Sizes {
            threads,
            mvars,
            thunks,
            ops,
        } = self.sizes;
        let switches = self
            .events
            .iter()
            .filter(|e| e.starts_with("<<\"rt_safepoint\""))
            .count();
        let spec = if self.asked { "AskedSpec" } else { "TurnsSpec" };
        let mut text = format!("SPECIFICATION {spec}\nCONSTANTS\n");
        for (name, value) in [
            ("Threads", set(threads)),
            ("MVars", set(mvars)),
            ("Thunks", set(thunks)),
        ] {
            writeln!(text, "    {name} = {value}").unwrap();
        }
        write!(text, "    MaxOps = {ops}\n    MaxSwitches = {switches}\n").unwrap();
        text + "INVARIANTS Far NotEnd\nCHECK_DEADLOCK FALSE\n"
    }
}
