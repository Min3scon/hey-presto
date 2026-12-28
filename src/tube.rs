//! Finds a YouTube video directly, which is far quicker than opening pages and clicking.
use crate::instant::encode;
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

/// The newest full video in a channel's feed, leaving out Shorts.
fn newest(feed: &str) -> Option<(String, String)> {
    feed.split("<entry>").skip(1).find(|e| !e.contains("/shorts/")).or_else(|| feed.split("<entry>").nth(1))
        .and_then(|e| Some((after(e, "<yt:videoId>", '<')?.to_string(), after(e, "<title>", '<')?.replace("&amp;", "&").replace("&quot;", "\"").replace("&#39;", "'"))))
}

/// The address of the newest video from the channel that best matches `name`, and its title.
pub fn latest(name: &str) -> Result<(String, String)> {
    let page = get(&format!("https://www.youtube.com/results?search_query={}&sp=EgIQAg%3D%3D", encode(name)))?;
    let id = after(&page, "\"channelRenderer\":{\"channelId\":\"", '"').filter(|i| i.starts_with("UC") && i.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')).ok_or_else(|| anyhow!("Couldn't find a YouTube channel called {name}"))?;
    let feed = get(&format!("https://www.youtube.com/feeds/videos.xml?channel_id={id}"))?;
    let (v, title) = newest(&feed).filter(|v| good_id(&v.0)).ok_or_else(|| anyhow!("{name} has no videos"))?;
    Ok((format!("https://www.youtube.com/watch?v={v}"), title))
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
    fn picks_the_newest_full_video() {
        let e = |id: &str, t: &str, kind: &str| format!("<entry><yt:videoId>{id}</yt:videoId><title>{t}</title><link rel=\"alternate\" href=\"https://www.youtube.com/{kind}\"/></entry>");
        let f = format!("<title>Channel</title>{}{}", e("aaaaaaaaaaa", "Short", "shorts/aaaaaaaaaaa"), e("bbbbbbbbbbb", "Q&amp;A", "watch?v=bbbbbbbbbbb"));
        assert_eq!(newest(&f), Some(("bbbbbbbbbbb".into(), "Q&A".into())));
        assert!(newest("<title>Nothing</title>").is_none());
        assert!(!good_id("a\"><script") && good_id("UuPoIBXOttw"));
    }
}
