use std::collections::HashMap;

const MOST_COPIES: usize = 100_000;

#[derive(Default)]
struct Part {
    elements: usize,
    parts: Vec<usize>,
    copied: Vec<String>,
    cost: Option<usize>,
}

pub fn is_reasonable(source: &str) -> bool {
    if !source.contains("<use") && !source.contains(":use") {
        return true;
    }
    let (mut parts, names) = read(source);
    let elements = parts.iter().map(|part| part.elements).sum::<usize>();
    cost(&mut parts, &names) <= elements.saturating_add(MOST_COPIES)
}

fn read(source: &str) -> (Vec<Part>, HashMap<String, usize>) {
    let mut parts = vec![Part::default()];
    let mut names = HashMap::new();
    let mut open = vec![0];
    let mut rest = source;
    while let Some(start) = rest.find('<') {
        rest = &rest[start..];
        let end = match rest {
            _ if rest.starts_with("<!--") => rest.find("-->"),
            _ if rest.starts_with("<![CDATA[") => rest.find("]]>"),
            _ => rest.find('>'),
        };
        let Some(end) = end else {
            break;
        };
        let tag = &rest[1..end];
        rest = &rest[end + 1..];
        if tag.starts_with(['!', '?']) {
            continue;
        }
        if tag.starts_with('/') {
            if open.len() > 1 {
                open.pop();
            }
            continue;
        }
        let parent = open.last().copied().unwrap_or(0);
        let mut place = parent;
        if let Some(name) = attribute(tag, "id") {
            place = parts.len();
            parts.push(Part::default());
            parts[parent].parts.push(place);
            names.insert(name.to_owned(), place);
        }
        parts[place].elements += 1;
        let name = tag.split([' ', '\t', '\r', '\n', '/']).next().unwrap_or_default();
        if name.rsplit(':').next() == Some("use")
            && let Some(target) = attribute(tag, "href").and_then(|target| target.strip_prefix('#'))
        {
            parts[place].copied.push(target.to_owned());
        }
        if !tag.ends_with('/') {
            open.push(place);
        }
    }
    (parts, names)
}

fn attribute<'a>(tag: &'a str, name: &str) -> Option<&'a str> {
    let found = tag.match_indices(name).find_map(|(at, _)| {
        let is_whole = tag[..at].ends_with([' ', '\t', '\r', '\n', ':', '"', '\'']);
        let value = tag[at + name.len()..].trim_start().strip_prefix('=')?;
        is_whole.then(|| value.trim_start())
    })?;
    let quote = found.chars().next().filter(|quote| matches!(quote, '"' | '\''))?;
    found[1..].split(quote).next()
}

fn cost(parts: &mut [Part], names: &HashMap<String, usize>) -> usize {
    let mut waiting = vec![(0, false)];
    let mut is_open = vec![false; parts.len()];
    while let Some((index, is_ready)) = waiting.pop() {
        if parts[index].cost.is_some() {
            continue;
        }
        let copied = parts[index].copied.iter().filter_map(|name| names.get(name));
        let inside: Vec<usize> = parts[index].parts.iter().chain(copied).copied().collect();
        if is_ready {
            let costs = inside.iter().map(|&part| parts[part].cost.unwrap_or(0));
            let whole = costs.fold(parts[index].elements, usize::saturating_add);
            parts[index].cost = Some(whole);
            continue;
        }
        if !std::mem::replace(&mut is_open[index], true) {
            waiting.push((index, true));
            waiting.extend(inside.into_iter().map(|part| (part, false)));
        }
    }
    parts[0].cost.unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn nested(levels: usize) -> String {
        let mut source = "<svg><defs><g id=\"a0\"><path d=\"M0 0\"/></g>".to_owned();
        for level in 1..levels {
            let copies = format!("<use xlink:href='#a{}'/>", level - 1).repeat(10);
            source += &format!("<g id=\"a{level}\">{copies}</g>");
        }
        source + &format!("</defs><use href=\"#a{}\"/></svg>", levels - 1)
    }

    #[test]
    fn refuses_only_exploding_copies() {
        assert!(is_reasonable(&nested(4)));
        assert!(!is_reasonable(&nested(9)));
        assert!(!is_reasonable(&nested(200)));
        assert!(is_reasonable("<svg><path d=\"M0 0\"/></svg>"));
        assert!(is_reasonable("<svg><g id=\"a\"><use href=\"#a\"/></g></svg>"));
        assert!(is_reasonable(&"<use href=\"#none\"/>".repeat(200_000)));
        for broken in [
            "<use",
            "<use href=>",
            "<use id=\"",
            "</g></g><use href='#'/>",
            "<!-- <use ",
        ] {
            assert!(is_reasonable(broken), "{broken}");
        }
    }
}
