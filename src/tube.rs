//! Finds a YouTube video directly, which is far quicker than opening pages and clicking.
use crate::{act::plain, instant::{encode, same}};
use anyhow::{Result, anyhow};

fn get(url: &str) -> Result<String> {
    // The cookie is YouTube's own "reject all" answer to its consent page.
    Ok(crate::brain::web_client(8).get(url).header("Cookie", "SOCS=CAI").header("Accept-Language", "en-GB").call()?.body_mut().with_config().limit(8 << 20).read_to_string()?)
}

fn after<'a>(s: &'a str, mark: &str, end: char) -> Option<&'a str> {
    let r = &s[s.find(mark)? + mark.len()..];
    Some(&r[..r.find(end)?])
}

fn good_id(id: &str) -> bool { id.len() == 11 && id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_') }

fn text(s: &str) -> String { s.replace("&lt;", "<").replace("&gt;", ">").replace("&quot;", "\"").replace("&#39;", "'").replace("&amp;", "&") }

pub struct Video { id: String, pub title: String, about: String, date: String, short: bool }

impl Video { pub fn id(&self) -> &str { &self.id } }

/// A channel and its last 15 videos, newest first.
pub struct Channel { id: String, pub name: String, handle: String, pub videos: Vec<Video> }

impl Channel {
    fn read(id: &str, name: &str, handle: &str, feed: &str) -> Self {
        let videos = feed.split("<entry>").skip(1).filter_map(|e| Some(Video {
            id: after(e, "<yt:videoId>", '<').filter(|i| good_id(i))?.into(),
            title: text(after(e, "<title>", '<')?),
            about: text(after(e, "<media:description>", '<').unwrap_or("")),
            date: after(e, "<published>", '<').unwrap_or("").chars().take(16).collect::<String>().replace('T', " "),
            short: e.contains("/shorts/"),
        })).collect();
        Self { id: id.into(), name: name.into(), handle: handle.into(), videos }
    }

    /// Words that aren't part of the channel's name, so they say what kind of video it should be.
    pub fn extra(&self, words: &str) -> Vec<String> {
        let name = plain(&self.name);
        let whole = |s: &str| s.chars().filter(|c| c.is_alphanumeric()).collect::<String>().to_lowercase();
        let (n, h) = (whole(&self.name), whole(&self.handle));
        if whole(words) == n || whole(words) == h { return vec![] }
        plain(words).split(' ').filter(|w| !w.is_empty() && !name.split(' ').any(|x| same(w, x)) && !(w.len() > 2 && (n.contains(w) || h.contains(w)))).map(String::from).collect()
    }

    /// Is this the channel all of these words are about, whatever else they say?
    pub fn named_in(&self, words: &str) -> bool { let w = plain(words); plain(&self.name).split(' ').all(|n| w.split(' ').any(|x| same(n, x))) }

    pub fn newest(&self) -> Option<&Video> { self.videos.iter().min_by_key(|v| v.short) }

    /// For the AI to choose from.
    pub fn list(&self) -> String {
        let mut s = format!("NEWEST VIDEOS on the YouTube channel \"{}\", newest first (id, time, title, how the description starts):\n", self.name);
        for v in &self.videos { s += &format!("{} {}{} \"{}\" {}\n", v.id, v.date, if v.short { " SHORT" } else { "" }, v.title, v.about.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(110).collect::<String>()) }
        s + &format!("Older ones: https://www.youtube.com/channel/{}/search?query=WORDS\n", self.id)
    }
}

pub fn address(id: &str) -> Result<String> { if good_id(id) { Ok(format!("https://www.youtube.com/watch?v={id}")) } else { Err(anyhow!("That isn't a video")) } }

/// The channel these words fit best. They can say more than its name.
pub fn channel(words: &str) -> Result<Channel> {
    let page = get(&format!("https://www.youtube.com/results?search_query={}&sp=EgIQAg%3D%3D", encode(words)))?;
    let c = &page[page.find("\"channelRenderer\":{").ok_or_else(|| anyhow!("Couldn't find a YouTube channel called {words}"))?..];
    let id = after(c, "\"channelId\":\"", '"').filter(|i| i.starts_with("UC") && i.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')).ok_or_else(|| anyhow!("Couldn't find a YouTube channel called {words}"))?;
    let name = after(c, "\"simpleText\":\"", '"').unwrap_or(words);
    let handle = after(c, "\"canonicalBaseUrl\":\"/@", '"').unwrap_or("");
    let c = Channel::read(id, name, handle, &get(&format!("https://www.youtube.com/feeds/videos.xml?channel_id={id}"))?);
    if c.videos.is_empty() { Err(anyhow!("{name} has no videos")) } else { Ok(c) }
}

/// The address of the top result for a search.
pub fn top(what: &str) -> Result<String> {
    let page = get(&format!("https://www.youtube.com/results?search_query={}", encode(what)))?;
    let v = after(&page, "\"videoRenderer\":{\"videoId\":\"", '"').or_else(|| after(&page, "\"videoId\":\"", '"')).filter(|v| good_id(v)).ok_or_else(|| anyhow!("Nothing on YouTube for {what}"))?;
    Ok(format!("https://www.youtube.com/watch?v={v}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn knows_the_newest_and_what_to_choose_from() {
        let e = |id: &str, t: &str, kind: &str, d: &str| format!("<entry><yt:videoId>{id}</yt:videoId><title>{t}</title><link rel=\"alternate\" href=\"https://www.youtube.com/{kind}\"/><published>2026-12-28T13:35:01+00:00</published><media:description>{d}</media:description></entry>");
        let f = format!("<title>Channel</title>{}{}{}", e("aaaaaaaaaaa", "Short", "shorts/aaaaaaaaaaa", ""), e("bbbbbbbbbbb", "Q&amp;A", "watch?v=bbbbbbbbbbb", "OG VID:\nhttps://youtu.be/x"), e("a\"><script", "Bad", "watch", ""));
        let c = Channel::read("UC1", "Joe Bartolozzi", "JoeBartolozzi", &f);
        assert_eq!((c.videos.len(), c.newest().unwrap().title.as_str()), (2, "Q&A"));
        assert!(c.list().contains("bbbbbbbbbbb 2026-12-28 13:35 \"Q&A\" OG VID: https://youtu.be/x"), "{}", c.list());
        assert_eq!(c.extra("joe bartolozzi reaction"), ["reaction"]);
        assert!(c.extra("joe bartolozzi").is_empty() && c.named_in("latest joe bartolozzi reaction") && !c.named_in("joe rogan"));
        let c = Channel::read("UC1", "Marques Brownlee", "mkbhd", "");
        assert!(c.extra("mkbhd").is_empty() && c.newest().is_none());
        assert!(Channel::read("UC1", "MrBeast", "MrBeast", "").extra("mr beast").is_empty());
        assert!(address("a\"><script").is_err() && address("UuPoIBXOttw").is_ok());
    }
}
