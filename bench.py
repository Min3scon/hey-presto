"""Puts the forty requests to a model on this computer and marks the first action.
  bench.py NAME full|short|shots|plus|line|gated|both|brief|local [part/parts] [no-grammar] [new|new2|multi|show|steps] [early] [whole]     needs llama-server on port 8080. Adds to results/NAME.jsonl"""
import json, os, re, statistics as st, sys, time, urllib.request
import cases, shots

HERE = os.path.dirname(os.path.abspath(__file__))
URL = os.environ.get("BENCH_URL", "http://127.0.0.1:8080/v1/chat/completions")
GRAMMAR = r'''
root ::= line MORE
line ::= "{\"do\":" act "}"
act ::= "\"open\",\"app\":" str | "\"url\",\"url\":" str | "\"play\"," ("\"search\":" | "\"channel\":") str | "\"focus\",\"window\":" str | "\"click\",\"id\":" id | "\"click\",\"name\":" str | "\"click\",\"x\":" num ",\"y\":" num | "\"type\",\"text\":" str (",\"enter\":true")? (",\"id\":" id)? | "\"key\",\"keys\":" str | "\"scroll\",\"by\":" "-"? num | "\"close\",\"id\":" id | "\"close\",\"window\":" str | "\"volume\",\"to\":" num | "\"look\"" | "\"ask\",\"text\":" str | "\"done\",\"say\":" str | "\"ignore\""
id ::= "\"e" [0-9]{1,3} "\""
num ::= [0-9]{1,4}
str ::= "\"" ([^"\\\x00-\x1F] | "\\" ["\\/nt]){1,240} "\""
'''

EARLIER = []
def post(path, body):
    with urllib.request.urlopen(urllib.request.Request(URL.split("/v1/")[0] + path, json.dumps(body).encode(), {"Content-Type": "application/json"}), timeout=900) as r: return json.load(r)

def early(system, text):
    """Reads everything up to the words he says, and writes nothing. Gives the seconds it took."""
    t = time.time(); p = post("/apply-template", {"messages": messages(system, text), "chat_template_kwargs": {"enable_thinking": False}})["prompt"]
    post("/completion", {"prompt": p[:p.rindex("USER SAID:") + 10], "n_predict": 0, "cache_prompt": True})
    return time.time() - t

def messages(system, text): return [{"role": "system", "content": system}] + [m for u, a in EARLIER for m in ({"role": "user", "content": u}, {"role": "assistant", "content": a})] + [{"role": "user", "content": text}]

WHOLE = False
def ask(system, text, grammar):
    body = {"model": "m", "stream": True, "temperature": 0, "max_tokens": 300, "cache_prompt": True, "timings_per_token": True, "chat_template_kwargs": {"enable_thinking": False},
            "messages": messages(system, text)}
    if grammar: body["grammar"] = GRAMMAR.replace("MORE", '("\\n" line){0,5}' if WHOLE else "")
    t, said, act, tm, raw = time.time(), "", None, {}, []
    with urllib.request.urlopen(urllib.request.Request(URL, json.dumps(body).encode(), {"Content-Type": "application/json"}), timeout=900) as r:
        for l in r:
            raw.append(l)
            if not l.startswith(b"data: {"): continue
            v = json.loads(l[6:]); tm = v.get("timings") or tm
            if v.get("choices"): said += v["choices"][0].get("delta", {}).get("content") or ""
            if "}" in said:
                act = act or time.time() - t
                if not WHOLE: break  # the first action is all that's marked
    if not said.strip(): print("EMPTY:", b"".join(raw[:3])[:700], "...", b"".join(raw[-3:])[-500:], flush=True)
    try: a = json.loads(said[said.index("{"):said.index("}") + 1])
    except ValueError: a = None
    return said, a, act or time.time() - t, tm

def lines(said):
    """Every action it wrote, as the app would read them. None for a line that isn't one."""
    out = []
    for l in said.strip().splitlines():
        if not l.strip() or l.strip().startswith("```"): continue
        try: out.append(json.loads(l[l.index("{"):l.rindex("}") + 1]))
        except ValueError: out.append(None)
    return out

def without(t):
    """The instructions without the lines about drawing on the screen."""
    return "\n".join(l for l in t.split("\n") if not re.search(r"\b(un)?mark\b", l))

def main():
    name, which = sys.argv[1:3]; rest = sys.argv[3:]
    part, parts = map(int, next((r for r in rest if "/" in r), "1/1").split("/")); grammar = "no-grammar" not in rest
    read = lambda n: open(os.path.join(HERE, n + ".txt"), encoding="utf-8").read()
    global EARLIER; EARLIER = {"shots": shots.SHOTS, "both": shots.TURNS, "brief": shots.TURNS, "local": shots.MORE}.get(which, [])
    global WHOLE; WHOLE = "whole" in rest
    system = shots.SYSTEM if which in ("shots", "brief") else shots.LOCAL if which == "local" else read("full") if which == "both" else read("full") + "\n" + read("extra") if which in ("line", "gated") else read("full") + "\n" + without(read("extra")) if which == "plus" else read(which)
    kind = next((k for k in ("new", "new2", "multi", "show", "steps") if k in rest), "forty")
    todo = {"new": cases.NEW, "new2": cases.NEW2, "multi": cases.MULTI, "show": cases.SHOW, "steps": cases.STEPS, "forty": cases.CASES}[kind]
    os.makedirs(os.path.join(HERE, "results"), exist_ok=True); out = open(os.path.join(HERE, "results", f"{name}-{which}-{kind}-{part}.jsonl"), "w", encoding="utf-8")
    t = time.time(); *_, w = ask(system, "Warm-up. Nothing on screen.\n\nUSER SAID: hello", grammar); print(f"{name} {which}: reading the instructions the first time took {time.time() - t:.1f} s, {w.get('prompt_n')} tokens", flush=True)
    got = []
    told = lambda c: which != "gated" or cases.shows(c[1])
    # Those with the same instructions run together, so they're only read twice.
    for i, case in sorted(enumerate(todo), key=lambda x: told(x[1])):
        if i % parts != part - 1: continue
        text = cases.describe_step(case) if kind == "steps" else cases.describe(case[0], case[1])
        if "early" in rest: print(f"   read the screen beforehand in {early(system, text):.1f} s", flush=True)
        said, a, act, tm = ask(system if told(case) else without(system), text, grammar)
        r = dict(name=name, prompt=which, case=i, screen=case[0], ask=case[1], said=said, right=cases.whole(case, lines(said)) if WHOLE else cases.right(case, a), act=round(act, 2), read=tm.get("prompt_n"), read_speed=round(tm.get("prompt_per_second") or 0, 1), write_speed=round(tm.get("predicted_per_second") or 0, 1), wrote=tm.get("predicted_n"))
        got.append(r); out.write(json.dumps(r) + "\n"); out.flush()
        print(f"{'ok   ' if r['right'] else 'WRONG'} {r['act']:6.2f}s read {r['read']} at {r['read_speed']}/s wrote {r['wrote']} at {r['write_speed']}/s | {case[1]} -> {said[:300]!r}", flush=True)
    a = [r["act"] for r in got]
    print(f"TOTAL {name} {which} {kind}: right {sum(r['right'] for r in got)}/{len(got)}  first action median {st.median(a):.2f} s, slowest {max(a):.2f} s  new tokens read, median {st.median(r['read'] or 0 for r in got)}", flush=True)

if __name__ == "__main__": main()
