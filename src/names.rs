//! Hears names that are on the screen: collects them, tells the recogniser to expect them, and puts them in where it nearly got them.

/// The most names to take from the screen, and the most titles. A long page would find names nobody said.
const MOST: usize = 80;

/// What pages, menus and buttons say, which isn't anybody's name. The words Presto's own commands use are left out as well.
const LABELS: &str = " home short subscription history playlist later liked setting help guide notification account profile option extension bookmark tool view format insert layout reference mailing review recent project library explore activity panel sidebar shop quest friend online offline status public private new old all none ok cancel apply done off live trending music gaming game sport movie film learning fashion podcast related restore expand collapse detail general overview code issue request action security insight release package tag today yesterday tomorrow top best popular latest sponsored ad advert privacy terms term cookie contact support feedback member channel group chat server user name password address date time size title content main navigation navigate toggle hide button link image picture photo camera gallery cart basket category product price free premium upgrade trial site information about bar box item less menu manager storage memory usage high low playing audio unread minute hour day week month year ago result filter default custom advanced basic control device system service access run publisher slide sheet doc note reader installer manual documentation learn first second third previous next back forward up down left right in out on watched queue mix radio song artist album track lyric unnamed untitled selected loading error warning info ";

/// The names worth listening out for in everything written on the screen, then the installed apps.
/// Longer titles come last. They're only there to show which words were heard right.
pub fn collect<'a>(screen: impl Iterator<Item = &'a str>, apps: &'a [String]) -> Vec<String> {
    let (mut names, mut titles) = (Vec::<String>::new(), Vec::<String>::new());
    let add = |v: &mut Vec<String>, s: &str, most: usize| if v.len() < most && !v.iter().any(|x| x.eq_ignore_ascii_case(s)) { v.push(s.into()) };
    for (s, most) in screen.map(|s| (s, MOST)).chain(apps.iter().map(|a| (a.as_str(), usize::MAX))) {
        // "(3) xQc - YouTube" and "Sam (direct message), Online"
        let s = s.strip_prefix('(').and_then(|r| r.split_once(") ")).map_or(s, |r| r.1);
        let s = s.split(" (").next().unwrap_or(s).replace(['–', '—', '|', '·'], "-");
        for part in s.split(" - ").map(str::trim) {
            let words: Vec<&str> = part.split_whitespace().collect();
            if words.len() < 3 { if likely(&words) { add(&mut names, part, most) } continue }
            // JackSucksAtLife is a name wherever it's written.
            for w in &words { if w.as_bytes().windows(2).any(|c| c[0].is_ascii_lowercase() && c[1].is_ascii_uppercase()) { add(&mut names, w.trim_matches(|c: char| !c.is_alphanumeric()), most) } }
            if part.len() < 100 { add(&mut titles, part, most) }
        }
    }
    names.append(&mut titles);
    names
}

/// "Kai Cenat" and "xQc", but not "Watch later", "10:32 PM" or "Subscriptions".
fn likely(words: &[&str]) -> bool {
    let everyday = |w: &&str| {
        let w = w.to_lowercase();
        let w = w.trim_matches(|c: char| !c.is_alphanumeric());
        [w, w.trim_end_matches('s')].iter().any(|w| LABELS.contains(&format!(" {w} ")) || crate::instant::everyday(w))
    };
    let all = words.concat();
    let letters = all.chars().filter(char::is_ascii_alphabetic).count();
    (3..30).contains(&letters) && letters * 2 > all.chars().count() && (words.len() == 1 || !words.iter().any(|w| w.starts_with(char::is_lowercase))) && !words.iter().all(everyday)
}

/// Puts in a name from the screen where words the recogniser was unsure of sound nearly the same: "aleo" is Ali-A.
/// `heard` is each word and how sure it was, 0 to 1.
pub fn names(heard: &[(String, f32)], screen: &[String]) -> String {
    const SMALL: &str = " the a an to for from on in of at it and or my me is with by video videos play click open go search youtube google put show latest newest one ones tab tabs window ";
    let bare = |i: usize| heard[i].0.trim_matches(['.', ',', '?', '!']).to_lowercase();
    let small = |i: usize| SMALL.contains(&format!(" {} ", bare(i)));
    let unsure = |i: usize| heard[i].1 < 0.65;
    let all = format!(" {} ", screen.join(" ").to_lowercase());
    // Three letters are too few to be nearly right.
    let keys: Vec<_> = screen.iter().map(|n| (n, sound(n))).filter(|k| k.1.len() > 3).collect();
    let (mut out, mut i) = (Vec::<String>::new(), 0);
    while i < heard.len() {
        let mut best = (0.151, 1, None);
        for n in 1..=4.min(heard.len() - i) {
            let end = i + n;
            if small(i) || small(end - 1) || !(i..end).any(unsure) { continue }
            // An unsure word right beside it means this is only part of what was said.
            if i > 0 && unsure(i - 1) && !small(i - 1) || end < heard.len() && unsure(end) && !small(end) { continue }
            let w: Vec<String> = (i..end).map(bare).collect();
            if all.contains(&format!(" {} ", w.join(" "))) { continue }
            let said = w.concat();
            let k = sound(said.strip_suffix("'s").unwrap_or(&said));
            for (name, key) in &keys { let d = apart(&k, key); if d < best.0 { best = (d, n, Some(name)) } }
        }
        let last = &heard[i + best.1 - 1].0;
        let own = if bare(i + best.1 - 1).ends_with("'s") { "'s" } else { "" };
        out.push(match best.2 { Some(n) => format!("{n}{own}{}", last.chars().last().filter(|c| ".,?!".contains(*c)).map(String::from).unwrap_or_default()), None => last.clone() });
        i += best.1;
    }
    out.join(" ")
}

/// A word as it sounds: spellings that sound alike made the same, doubles dropped.
fn sound(s: &str) -> Vec<char> {
    let mut s: String = s.to_lowercase().chars().filter(|c| c.is_ascii_alphanumeric()).collect();
    for (a, b) in [("ph", "f"), ("ck", "k"), ("x", "ks"), ("qu", "kw"), ("q", "k"), ("y", "i")] { s = s.replace(a, b) }
    let mut v: Vec<char> = s.chars().collect();
    v.dedup();
    v
}

/// How different two sounds are: 0 is the same, 1 is nothing alike. Vowels and pairs like b and p are easily misheard, so they count for less.
fn apart(a: &[char], b: &[char]) -> f32 {
    let swap = |x: char, y: char| if x == y { 0.0 } else if ["aeiou", "bp", "fv", "ckg", "csz", "gj", "dt", "mn"].iter().any(|g| g.contains(x) && g.contains(y)) { 0.3 } else { 1.0 };
    let gap = |c: char| if "aeiouhr".contains(c) { 0.4 } else { 0.8 };
    let mut row = vec![0.0f32];
    for c in b { row.push(row[row.len() - 1] + gap(*c)) }
    for x in a {
        let mut last = row[0];
        row[0] += gap(*x);
        for j in 0..b.len() { let up = row[j + 1]; row[j + 1] = (last + swap(*x, b[j])).min(up + gap(*x)).min(row[j] + gap(b[j])); last = up }
    }
    row[b.len()] / a.len().max(b.len()).max(1) as f32
}

/// The names on screen for the recogniser to listen out for, also the way they're said: "JackSucksAtLife" is "Jack Sucks At Life", "MKBHD" is "M K B H D".
/// Longer titles are left out: they made it lose the end of "the crazy uncle one". It has no digits, and one name it can't spell switches the whole list off, so those are left out.
pub fn hotwords(screen: &[String]) -> String {
    let mut out = Vec::<String>::new();
    for n in screen.iter().filter(|n| n.split_whitespace().count() < 3) {
        let n = if n.len() < 4 { n.to_uppercase() } else { n.clone() }; // xQc is said and written like KSI
        let n: Vec<char> = n.chars().map(|c| if c.is_ascii_alphanumeric() || c == '\'' { c } else { ' ' }).collect();
        let (mut split, mut letters) = (String::new(), String::new());
        for (i, &c) in n.iter().enumerate() {
            let (before, after) = (i.checked_sub(1).map_or(' ', |j| n[j]), n.get(i + 1).copied().unwrap_or(' '));
            if c.is_uppercase() && (before.is_lowercase() || before.is_uppercase() && after.is_lowercase()) { split.push(' ') }
            split.push(c);
        }
        for w in split.split_whitespace() {
            let caps = w.len() > 1 && w.chars().all(|c| c.is_uppercase());
            for c in w.chars() { letters.push(c); if caps { letters.push(' ') } }
            letters.push(' ');
        }
        for f in [n.iter().collect(), split, letters] {
            let f = f.split_whitespace().collect::<Vec<_>>().join(" ");
            if !f.is_empty() && !f.contains(|c: char| c.is_ascii_digit()) && !out.contains(&f) { out.push(f) }
        }
    }
    out.join("/")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn collects_names_and_leaves_out_labels() {
        let apps = ["Spotify", "Blender 5.1", "OBS Studio (64bit)", "Epic Games Launcher", "Settings"].map(String::from);
        let screen = ["(149) xQc plays a game with JackSucksAtLife! - YouTube – Audio playing", "Home", "Subscriptions", "Watch Later", "Skip navigation", "More actions", "Next", "10:32 PM", "25 minutes",
            "Kai Cenat", "kai cenat", "zi8gzag", "Tom Example (direct message), Online", "Crazy Uncle Compilation | Best Of", "Subscribe", "🥺🥺", "Beyoncé", ""];
        let got = collect(screen.into_iter(), &apps);
        assert_eq!(got, ["xQc", "JackSucksAtLife", "Kai Cenat", "zi8gzag", "Tom Example", "Beyoncé", "Blender 5.1", "OBS Studio", "xQc plays a game with JackSucksAtLife!", "Crazy Uncle Compilation", "Epic Games Launcher"]);
        // A long page doesn't crowd out the apps, or grow the list without end.
        let many: Vec<String> = (0..500).map(|i| ["B", "D", "K", "M", "T"][i % 5].to_string() + &"aeiou"[i / 5 % 5..=i / 5 % 5] + ["l", "n", "r", "v"][i / 25 % 4] + ["ax", "ex", "ix", "ox", "ux"][i / 100]).collect();
        let got = collect(many.iter().map(String::as_str), &apps);
        assert!(got.len() == MOST + 3 && got.contains(&"OBS Studio".to_string()), "{got:?}");
    }

    #[test]
    fn puts_in_names_from_the_screen() {
        let screen = ["Ali-A", "Joe Bartolozzi", "KSI", "Sidemen", "Pokimane", "GeoGuessr"].map(String::from);
        // A * marks a word it was unsure of.
        let go = |s: &str| names(&s.split(' ').map(|w| (w.replace('*', ""), if w.ends_with('*') { 0.5 } else { 0.95 })).collect::<Vec<_>>(), &screen);
        assert_eq!(go("search youtube for aleo.*"), "search youtube for Ali-A.");
        assert_eq!(go("play joe barto* lossi* on youtube"), "play Joe Bartolozzi on youtube");
        assert_eq!(go("open the latest geogesser* video"), "open the latest GeoGuessr video");
        assert_eq!(go("play geogesser's* newest video"), "play GeoGuessr's newest video");
        // Sure of it, only half of what was said, or nothing like it: left as heard.
        for s in ["search youtube for pokemon cards", "close the side menu", "play casey* nistat* on youtube", "search for a pasta* recipe", "play the sidemen one*"] { assert_eq!(go(s), s.replace('*', "")) }
    }

    #[test]
    fn spells_names_the_way_they_are_said() {
        assert_eq!(hotwords(&["JackSucksAtLife", "MKBHD", "Ali-A", "zi8gzag", "xQc", "Crazy Uncle Compilation"].map(String::from)), "JackSucksAtLife/Jack Sucks At Life/MKBHD/M K B H D/Ali A/XQC/X Q C");
    }
}
