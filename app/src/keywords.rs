//! Keyword library in Lightroom's export format: one keyword per line, hierarchy by tab indentation,
//! `{synonym}` lines under a keyword, `[category]` for keywords that are only containers.
//! The same text file can be imported from and exported to Lightroom Classic and Photo Mechanic.

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Node {
    pub name: String,
    pub synonyms: Vec<String>,
    /// `[name]`: a grouping level that is not written as a keyword itself.
    pub category: bool,
    pub children: Vec<Node>,
}

pub fn parse(text: &str) -> Vec<Node> {
    let mut roots: Vec<Node> = Vec::new();
    // Stack of indices into the tree: path from the root to the last node of each depth.
    let mut stack: Vec<usize> = Vec::new();
    for raw in text.lines() {
        if raw.trim().is_empty() {
            continue;
        }
        let depth = raw.chars().take_while(|c| *c == '\t').count();
        let t = raw.trim();
        if t.starts_with('{') && t.ends_with('}') {
            // Synonym of the keyword one level up.
            if let Some(n) = node_at(&mut roots, &stack[..depth.min(stack.len())]) {
                n.synonyms.push(t[1..t.len() - 1].trim().to_string());
            }
            continue;
        }
        let (name, category) = if t.starts_with('[') && t.ends_with(']') { (t[1..t.len() - 1].trim().to_string(), true) } else { (t.to_string(), false) };
        let depth = depth.min(stack.len());
        stack.truncate(depth);
        let list = match children_at(&mut roots, &stack) {
            Some(l) => l,
            None => continue,
        };
        list.push(Node { name, synonyms: Vec::new(), category, children: Vec::new() });
        stack.push(list.len() - 1);
    }
    roots
}

fn children_at<'a>(roots: &'a mut Vec<Node>, path: &[usize]) -> Option<&'a mut Vec<Node>> {
    let mut list = roots;
    for &i in path {
        list = &mut list.get_mut(i)?.children;
    }
    Some(list)
}

fn node_at<'a>(roots: &'a mut [Node], path: &[usize]) -> Option<&'a mut Node> {
    let (&last, head) = path.split_last()?;
    let mut list = roots;
    for &i in head {
        list = &mut list.get_mut(i)?.children;
    }
    list.get_mut(last)
}

pub fn serialize(nodes: &[Node]) -> String {
    fn walk(out: &mut String, n: &Node, depth: usize) {
        let tabs = "\t".repeat(depth);
        if n.category {
            out.push_str(&format!("{tabs}[{}]\n", n.name));
        } else {
            out.push_str(&format!("{tabs}{}\n", n.name));
        }
        for s in &n.synonyms {
            out.push_str(&format!("{tabs}\t{{{s}}}\n"));
        }
        for c in &n.children {
            walk(out, c, depth + 1);
        }
    }
    let mut out = String::new();
    for n in nodes {
        walk(&mut out, n, 0);
    }
    out
}

/// Every keyword as its full path `A|B|C` (categories included in paths, not as keywords).
pub fn paths(nodes: &[Node]) -> Vec<(String, bool)> {
    fn walk(out: &mut Vec<(String, bool)>, n: &Node, prefix: &str) {
        let p = if prefix.is_empty() { n.name.clone() } else { format!("{prefix}|{}", n.name) };
        out.push((p.clone(), n.category));
        for c in &n.children {
            walk(out, c, &p);
        }
    }
    let mut out = Vec::new();
    for n in nodes {
        walk(&mut out, n, "");
    }
    out
}

/// Adds a path `A|B|C` to the tree (creating missing levels).
pub fn insert(nodes: &mut Vec<Node>, path: &str) {
    let mut list = nodes;
    for part in path.split('|').map(str::trim).filter(|p| !p.is_empty()) {
        let pos = match list.iter().position(|n| n.name.eq_ignore_ascii_case(part)) {
            Some(p) => p,
            None => {
                list.push(Node { name: part.to_string(), ..Default::default() });
                list.len() - 1
            }
        };
        list = &mut list[pos].children;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const LR: &str = "[Luoghi]\n\tItalia\n\t\tRoma\n\t\t\t{Rome}\n\t\tMilano\nPersone\n\tFamiglia\nEventi\n";

    #[test]
    fn lightroom_export_round_trip() {
        let t = parse(LR);
        assert_eq!(t.len(), 3);
        assert!(t[0].category && t[0].name == "Luoghi");
        assert_eq!(t[0].children[0].children[0].synonyms, vec!["Rome".to_string()]);
        assert_eq!(serialize(&t), LR);
        let p = paths(&t);
        assert!(p.contains(&("Luoghi|Italia|Roma".to_string(), false)));
        let mut t2 = t.clone();
        insert(&mut t2, "Luoghi|Italia|Napoli");
        insert(&mut t2, "Sport|Calcio");
        assert!(paths(&t2).iter().any(|(p, _)| p == "Luoghi|Italia|Napoli"));
        assert_eq!(t2.len(), 4);
    }
}
