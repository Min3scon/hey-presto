# Free AIs, and what their terms say

Read on 28 December 2026, on each company's own site. The test for each: may one person use their own free account or key in a desktop app, for themselves, in the UK? Hey Presto sends your words, the names of your windows, the text on the screen and a picture of it, so what happens to those matters too. Terms change, so check again before adding one. This is a reading of the terms, not legal advice.

## Offered

| AI | May you use it here? | Age | What happens to what's sent | Free limit | Pictures |
|---|---|---|---|---|---|
| **Cloudflare** Workers AI | Yes. A free service of its [self-serve agreement](https://www.cloudflare.com/terms/) (a new version starts 15 January 2027) | None given | [Not kept, and not used for training](https://developers.cloudflare.com/workers-ai/platform/data-usage/) | [10,000 neurons a day](https://developers.cloudflare.com/workers-ai/platform/pricing/), from midnight UTC. About 200 to 350 requests (our estimate) | Yes |
| **Vercel** AI Gateway | Yes. The Hobby plan is [for personal or non-commercial use](https://vercel.com/legal/terms) | 16 | The gateway [doesn't train on it](https://vercel.com/docs/ai-gateway/security-and-compliance/disallow-prompt-training), and Hey Presto asks with every request that it only goes to companies that don't either. They may still keep it for a while. Vercel may train on other things in a Hobby account unless you switch that off | [$5 a month](https://vercel.com/docs/ai-gateway/pricing). A few thousand requests (our estimate). It [needs a payment card on file](https://vercel.com/docs/ai-gateway/faq). Buying credit ends the free $5 | Yes |
| **OpenRouter** free models | Yes. Nothing in its [terms](https://openrouter.ai/terms) rules it out | 18 | OpenRouter keeps nothing unless you let it. The [company running the model](https://openrouter.ai/docs/guides/privacy/provider-logging) may keep it and train on it: for the free model used here that's Google | [20 a minute, 50 a day](https://openrouter.ai/docs/api-reference/limits) | Yes |
| **ChatGPT** through OpenAI's own Codex program | Yes. OpenAI makes it for ["deep integration inside your own product"](https://learn.chatgpt.com/docs/app-server), and says Codex is [included with ChatGPT plans](https://help.openai.com/en/articles/11369540), including Free | [13](https://openai.com/policies/row-terms-of-use/) | OpenAI [may train on it](https://help.openai.com/en/articles/5722486-how-your-data-is-used-to-improve-model-performance) until you turn off **Improve the model for everyone** in ChatGPT's settings, under **Data controls** | Not published | Yes |
| **On this Mac** | Yes. It runs on the Mac itself | None | Never leaves the Mac | None | No |

## Offered, but not really free

| AI | What we found |
|---|---|
| Grok | Its own program, which xAI says is [fit for scripts and other apps](https://docs.grok.com/build/overview). Its [plans page](https://docs.grok.com/build/agents-window/models-and-pricing) says Free includes limited use |
| Qwen | Its own program. Signing in now [needs a Plus or Pro plan](https://qwenlm.github.io/qwen-code-docs/en/users/configuration/auth/). The free sign-in is gone |
| Kimi | Its own program, [part of a paid membership](https://www.kimi.com/code/docs/en/). Its page doesn't say whether other apps may start it |
| DeepSeek | A key with credit on it. Its [terms](https://cdn.deepseek.com/policies/en-US/deepseek-open-platform-terms-of-service.html) allow personal use, and send you to its privacy policy for what happens to what you send |

## Left out

| AI | Why |
|---|---|
| Google Gemini | [Its terms](https://aistudio.google.com/docs/terms) say "not for consumer use", and only paid use is allowed in apps for people in the UK, the EEA and Switzerland |
| Groq | [Its agreement](https://console.groq.com/docs/legal/services-agreement) says "not for consumer use" |
| Mistral | [Its consumer terms](https://legal.mistral.ai/terms/row-consumer-terms) say its APIs "are limited to business customers". Free use is also trained on unless you opt out |
| NVIDIA NIM | [Its trial terms](https://assets.ngc.nvidia.com/products/api-catalog/legal/NVIDIA%20API%20Trial%20Terms%20of%20Service.pdf) allow testing only, and no personal data. A picture of a screen is full of it. The same goes for NVIDIA's free models on OpenRouter |
| OpenCode Zen | [Its page](https://opencode.ai/docs/zen/) says "Free-tier chat models require OpenCode" |
| Z.ai (GLM) | One free model sees pictures, but [its terms](https://docs.z.ai/legal-agreement/terms-of-use) forbid "unauthorized third-party software" without saying what that is, so an account could be closed |
| GitHub Models | [Closed on 30 July 2026](https://docs.github.com/en/github-models/use-github-models/prototyping-with-ai-models) |
| Cerebras | [No lasting free tier](https://inference-docs.cerebras.ai/support/rate-limits): $5 of credit that ends after 30 days. Its [terms](https://www.cerebras.ai/terms-of-service) would allow personal use |
| Hugging Face, SambaNova, Ollama's cloud | Nothing free any more: [Hugging Face](https://huggingface.co/docs/inference-providers/pricing), [SambaNova](https://docs.sambanova.ai/docs/en/models/rate-limits), [Ollama](https://ollama.com/pricing) |
| The claude.ai, chatgpt.com and grok.com websites | Driving a website, or borrowing its sign-in, can get an account closed. Hey Presto never does it |

A Gemini or Groq key saved in an older version of Hey Presto still works, but the terms above apply to it. Switch it off in settings to stop using it.
