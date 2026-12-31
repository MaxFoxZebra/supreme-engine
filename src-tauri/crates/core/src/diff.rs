//! What changed between two texts, line by line.
//!
//! The matching is that of Python's `difflib.SequenceMatcher` (without its
//! guess at junk), so a version shows the same changes whichever side of the
//! app is asked.

use std::collections::HashMap;

use serde_json::{json, Value};

use crate::py;

/// A run of lines: `a[i1..i2]` stands where `b[j1..j2]` does now.
#[derive(Debug, PartialEq, Eq)]
pub struct Op {
    pub same: bool,
    pub i: std::ops::Range<usize>,
    pub j: std::ops::Range<usize>,
}

/// The longest run both have within the ranges given, the earliest in `a`,
/// then in `b`, of those equally long: where it starts in each, and its size.
fn longest(
    a: &[&str],
    at: &HashMap<&str, Vec<usize>>,
    (alo, ahi, blo, bhi): (usize, usize, usize, usize),
) -> (usize, usize, usize) {
    let mut best = (alo, blo, 0);
    // How long the run ending at each line of `b` is.
    let mut runs: HashMap<usize, usize> = HashMap::new();
    for (i, line) in a.iter().enumerate().take(ahi).skip(alo) {
        let mut now = HashMap::new();
        for &j in at.get(line).into_iter().flatten() {
            if j < blo {
                continue;
            }
            if j >= bhi {
                break;
            }
            let before = j.checked_sub(1).and_then(|j| runs.get(&j));
            let k = before.copied().unwrap_or(0) + 1;
            now.insert(j, k);
            if k > best.2 {
                best = (i + 1 - k, j + 1 - k, k);
            }
        }
        runs = now;
    }
    best
}

/// How to get from one sequence to the other: `get_opcodes()`.
pub fn ops(a: &[&str], b: &[&str]) -> Vec<Op> {
    let mut at: HashMap<&str, Vec<usize>> = HashMap::new();
    for (j, line) in b.iter().enumerate() {
        at.entry(line).or_default().push(j);
    }
    let mut blocks = Vec::new();
    let mut todo = vec![(0, a.len(), 0, b.len())];
    while let Some(part) = todo.pop() {
        let (alo, ahi, blo, bhi) = part;
        let (i, j, k) = longest(a, &at, part);
        if k == 0 {
            continue;
        }
        blocks.push((i, j, k));
        if alo < i && blo < j {
            todo.push((alo, i, blo, j));
        }
        if i + k < ahi && j + k < bhi {
            todo.push((i + k, ahi, j + k, bhi));
        }
    }
    blocks.sort_unstable();
    blocks.push((a.len(), b.len(), 0));
    let mut out: Vec<Op> = Vec::new();
    let (mut i, mut j) = (0, 0);
    for (bi, bj, k) in blocks {
        if i < bi || j < bj {
            out.push(Op {
                same: false,
                i: i..bi,
                j: j..bj,
            });
        }
        (i, j) = (bi + k, bj + k);
        if k == 0 {
            continue;
        }
        match out.last_mut() {
            // Two blocks side by side are one.
            Some(last) if last.same => (last.i.end, last.j.end) = (i, j),
            _ => out.push(Op {
                same: true,
                i: bi..i,
                j: bj..j,
            }),
        }
    }
    out
}

/// Line by line: `{t: "same" | "add" | "del" | "skip", text}`. A long run of
/// unchanged lines keeps three beside each change and says how many it left
/// out.
pub fn lines(old: &str, new: &str) -> Value {
    const CONTEXT: usize = 3;
    let (a, b) = (py::lines(old), py::lines(new));
    let ops = ops(&a, &b);
    let mut out = Vec::new();
    let mut put = |t: &str, lines: &[&str]| {
        out.extend(lines.iter().map(|x| json!({"t": t, "text": x})));
    };
    for (k, op) in ops.iter().enumerate() {
        let run = &a[op.i.clone()];
        if !op.same {
            put("del", run);
            put("add", &b[op.j.clone()]);
            continue;
        }
        let head = if k > 0 { CONTEXT } else { 0 };
        let tail = if k + 1 < ops.len() { CONTEXT } else { 0 };
        if run.len() > head + tail + 1 {
            put("same", &run[..head]);
            let n = run.len() - head - tail;
            put("skip", &[&format!("{n} unchanged lines")]);
            put("same", &run[run.len() - tail..]);
        } else {
            put("same", run);
        }
    }
    Value::Array(out)
}

/// How many lines came and went.
pub fn summary(old: &str, new: &str) -> Value {
    let (a, b) = (py::lines(old), py::lines(new));
    let (mut added, mut removed) = (0, 0);
    for op in ops(&a, &b).iter().filter(|op| !op.same) {
        removed += op.i.len();
        added += op.j.len();
    }
    json!({"added": added, "removed": removed})
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_change_among_many_lines() {
        let old: String = (0..20).map(|n| format!("line {n}\n")).collect();
        let new = old.replace("line 10\n", "ten\nand a half\n");
        assert_eq!(summary(&old, &new), json!({"added": 2, "removed": 1}));
        let said: Vec<String> = lines(&old, &new)
            .as_array()
            .unwrap()
            .iter()
            .map(|l| {
                format!(
                    "{} {}",
                    l["t"].as_str().unwrap(),
                    l["text"].as_str().unwrap()
                )
            })
            .collect();
        assert_eq!(
            said,
            [
                "skip 7 unchanged lines",
                "same line 7",
                "same line 8",
                "same line 9",
                "del line 10",
                "add ten",
                "add and a half",
                "same line 11",
                "same line 12",
                "same line 13",
                "skip 6 unchanged lines",
            ]
        );
        assert_eq!(lines("", ""), json!([]));
        assert_eq!(summary("a\nb", "a\nb"), json!({"added": 0, "removed": 0}));
    }
}
