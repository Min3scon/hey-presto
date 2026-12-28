//! The AIs reached with a key of your own: where each one is, and what it costs. docs/free-ai.md has the terms behind the choice.
use crate::{brain::Account, instant, local};

/// Name, address, the best quick model that's free there and can see pictures, and the page where a key is made.
type Service = (&'static str, &'static str, &'static str, &'static str);

/// From the top down. All of them speak the common chat format.
const OFFERED: [Service; 4] = [
    ("Cloudflare", "https://api.cloudflare.com/client/v4/accounts/{id}/ai/v1", "@cf/google/gemma-4-26b-a4b-it", "https://dash.cloudflare.com/?to=/:account/ai/workers-ai"),
    ("Vercel", "https://ai-gateway.vercel.sh/v1", "google/gemma-4-26b-a4b-it", "https://vercel.com/d?to=%2F%5Bteam%5D%2F%7E%2Fai-gateway%2Fapi-keys%3FshowCreateKeyModal%3Dtrue&title=AI+Gateway+API+Keys"),
    ("OpenRouter", "https://openrouter.ai/api/v1", "google/gemma-4-26b-a4b-it:free", "https://openrouter.ai/settings/keys"),
    ("DeepSeek", "https://api.deepseek.com/v1", "deepseek-flash", "https://platform.deepseek.com/api_keys"),
];

/// No longer offered: their terms rule out consumers, or free use in the UK. A key saved earlier still works.
const RETIRED: [Service; 2] = [
    ("Groq", "https://api.groq.com/openai/v1", "qwen/qwen3.8-27b", "https://console.groq.com/keys"),
    ("Gemini", "https://generativelanguage.googleapis.com/v1beta/openai", "gemini-3.5-flash-lite", "https://aistudio.google.com/apikey"),
];

fn account(s: &Service) -> Account { Account::key(s.0, s.1, s.2) }
pub fn offered() -> Vec<Account> { OFFERED.iter().map(account).collect() }
pub fn retired() -> Vec<Account> { RETIRED.iter().map(account).collect() }

/// Where a key is made.
pub fn key_page(name: &str) -> Option<&'static str> { OFFERED.iter().chain(&RETIRED).find(|s| s.0 == name).map(|s| s.3) }

/// What it costs and what becomes of the words and pictures it's sent, for somebody choosing one.
pub fn about(name: &str) -> &'static str {
    match name {
        "Cloudflare" => "Free, no card. Doesn't train on it",
        "Vercel" => "$5 free a month, needs a card. No training",
        "OpenRouter" => "Free. The maker may keep it and train on it",
        "ChatGPT" => "Free plan works. Trains on it unless told not to",
        local::NAME => "By Alibaba, packed by Unsloth",
        "Grok" => "Paid plan. Its free use is limited",
        "Claude" => "Pro or Max plan",
        "Kimi" | "Qwen" => "Paid plan",
        "DeepSeek" => "Needs credit on it",
        _ => "Needs a key",
    }
}

/// Free ones come first in the list of AIs to add.
pub fn free(name: &str) -> bool { matches!(name, "Cloudflare" | "Vercel" | "OpenRouter" | "ChatGPT" | local::NAME) }

/// "Use Gemini", "switch back to ChatGPT", "use Claude again": the AIs that could mean, likeliest first. Speech is spelled the way it's heard.
/// It has to be the whole sentence, so "use Chrome" and "use Claude to write an email" go on as before.
pub fn asked(said: &str) -> Option<&'static [&'static str]> {
    let s = instant::clean(said).1;
    let s = ["switch back to ", "switch to ", "change back to ", "change to ", "go back to using ", "start using ", "use "].iter().find_map(|p| s.strip_prefix(p))?;
    let s = [" again", " instead", " from now on", " first"].iter().find_map(|e| s.strip_suffix(e)).unwrap_or(s);
    Some(match s {
        "claude" | "claud" | "clawed" | "cloud" => &["Claude"],
        "chatgpt" | "chat gpt" | "gpt" => &["ChatGPT"],
        "grok" | "groq" | "grock" => &["Grok", "Groq"],
        "gemini" | "jemini" => &["Gemini"],
        "kimi" | "kimmy" => &["Kimi"],
        "qwen" | "quen" | "kwen" => &["Qwen"],
        "cloudflare" | "cloud flare" => &["Cloudflare"],
        "vercel" | "versel" | "vercell" => &["Vercel"],
        "openrouter" | "open router" => &["OpenRouter"],
        "deepseek" | "deep seek" => &["DeepSeek"],
        "the ai on this mac" | "the one on this mac" | "the local ai" => &[local::NAME],
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn knows_when_another_ai_is_asked_for() {
        for (s, n) in [("Use Gemini.", "Gemini"), ("Switch to ChatGPT", "ChatGPT"), ("switch to chat g p t", "ChatGPT"), ("Hey Presto, use Claude again please", "Claude"), ("use cloud again", "Claude"), ("switch back to Grok", "Grok"), ("Use Cloudflare instead", "Cloudflare"), ("use open router from now on", "OpenRouter"), ("Can you use Vercel now?", "Vercel")] {
            assert_eq!(asked(s).map(|n| n[0]), Some(n), "{s}");
        }
        for s in ["use Chrome", "switch to Chrome", "switch to the Claude window", "use Claude to write an email", "switch to the next tab", "open ChatGPT", "go to Claude", "what's the use of Claude", "use", "I use Claude", "use cloud storage"] { assert_eq!(asked(s), None, "{s}") }
    }

    #[test]
    fn every_service_says_where_its_key_is_and_what_it_does_with_what_it_is_sent() {
        for a in offered() { assert!(key_page(a.label()).is_some() && about(a.label()) != about(""), "{}", a.label()) }
        // An AI somebody can ask for by name is one that's offered, or was.
        for s in ["claude", "chatgpt", "grok", "kimi", "qwen", "cloudflare", "vercel", "openrouter", "deepseek"] {
            assert!(crate::brain::everyone().iter().any(|a| a.label() == asked(&format!("use {s}")).unwrap()[0]), "{s}");
        }
    }
}
