"""Does saving the read instructions to disk spare a fresh start from reading them again, and do later requests still go back to them?"""
import os, subprocess, sys, time, urllib.request
import bench, cases, shots
bench.EARLIER = shots.MORE; bench.WHOLE = True
def start():
    t = time.time()
    p = subprocess.Popen(["llama/llama-server", "-m", "model.gguf", "--device", "none", "-c", "4096", "-np", "1", "--cache-ram", "0", "--jinja", "--reasoning-budget", "0", "--port", "8080", "--slot-save-path", "slots"], stdout=open("server.txt", "a"), stderr=subprocess.STDOUT)
    while True:
        try: urllib.request.urlopen("http://localhost:8080/health", timeout=1); break
        except Exception: time.sleep(0.05)
    print(f"loaded in {time.time() - t:.1f} s", flush=True); return p
def prime():
    t = time.time(); p = bench.post("/apply-template", {"messages": bench.messages(shots.LOCAL, "@@"), "chat_template_kwargs": {"enable_thinking": False}})["prompt"]
    r = bench.post("/completion", {"prompt": p[:p.index("@@")], "n_predict": 0, "cache_prompt": True}); print(f"primed in {time.time() - t:.2f} s, read {r['timings'].get('prompt_n')} tokens", flush=True)
def three():
    for case in (cases.CASES[0], cases.CASES[7], cases.CASES[14], cases.CASES[8]):
        said, a, act, tm = bench.ask(shots.LOCAL, cases.describe(case[0], case[1]), True); print(f"   {act:.1f} s, read {tm.get('prompt_n')} tokens, {case[1]} -> {said!r}", flush=True)
os.makedirs("slots", exist_ok=True)
for how in ("nothing saved", "saved once"):
    print("==", how); p = start()
    if how == "saved once": t = time.time(); print(bench.post("/slots/0?action=restore", {"filename": "primed.bin"}), f"{time.time() - t:.2f} s", flush=True)
    prime()
    if how != "saved once": t = time.time(); print(bench.post("/slots/0?action=save", {"filename": "primed.bin"}), f"{time.time() - t:.2f} s", os.path.getsize("slots/primed.bin") / 1e6, "MB", flush=True)
    three(); p.terminate(); p.wait()
