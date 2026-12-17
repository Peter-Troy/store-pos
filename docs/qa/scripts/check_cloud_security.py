"""QA check: is the cloud locked to people who are not signed in?

Plays the part of a stranger who has a copy of the app (and so has the
publishable key) but no cloud account. Everything here should be refused.

Run:   python -I docs/qa/scripts/check_cloud_security.py           (test project)
       python -I docs/qa/scripts/check_cloud_security.py live      (live project)

The keys are read from C:\\StorePOS\\supabase-config.json; none are kept in this file.
On the LIVE project only read-only questions are asked. On the TEST project the
script also tries to write, to prove writing is refused. Nothing is created
unless a check fails, and a failure is reported loudly.
Exit code is 1 when anything failed.
"""
import json
import sys
import urllib.error
import urllib.request

ENV = sys.argv[1] if len(sys.argv) > 1 else "test"
cfg = json.load(open(r"C:\StorePOS\supabase-config.json", encoding="utf-8"))[ENV]
URL, KEY = cfg["url"].rstrip("/"), cfg["anon_key"]

TABLES = ["stores", "devices", "users", "items", "item_images", "sales", "sale_lines", "stock_movements",
          "audit_log", "device_sessions", "store_members", "daily_snapshots"]
results = []


def call(method, path, body=None, prefer=None):
    """Returns (http_status, parsed_json_or_text)."""
    headers = {"apikey": KEY, "Authorization": f"Bearer {KEY}", "Content-Type": "application/json"}
    if prefer:
        headers["Prefer"] = prefer
    data = json.dumps(body).encode() if body is not None else None
    req = urllib.request.Request(URL + path, data=data, method=method, headers=headers)
    try:
        with urllib.request.urlopen(req, timeout=20) as r:
            text = r.read().decode()
            status = r.status
    except urllib.error.HTTPError as e:
        text, status = e.read().decode(), e.code
    try:
        return status, json.loads(text) if text else None
    except ValueError:
        return status, text


def record(cid, title, ok, detail=""):
    results.append((cid, "PASS" if ok else "FAIL", title, detail))


def refused(status, body):
    """True when the cloud said no, or did nothing."""
    return status in (401, 403, 404) or (status < 300 and body in (None, [], ""))


# ---- Setup -------------------------------------------------------------------
s, b = call("POST", "/rest/v1/rpc/sync_heads", {})
schema_ready = s == 200
record("C01", "The cloud tables are set up (schema.sql has been run)", schema_ready, f"HTTP {s}")

s, b = call("GET", "/auth/v1/settings")
signup_off = isinstance(b, dict) and b.get("disable_signup") is True
record("C02", "Strangers cannot create their own cloud account (sign-ups are off)", signup_off,
       f"disable_signup = {b.get('disable_signup') if isinstance(b, dict) else b}")

if schema_ready:
    # ---- Reading ---------------------------------------------------------------
    leaks = []
    for t in TABLES:
        s, b = call("GET", f"/rest/v1/{t}?select=*&limit=1")
        if not refused(s, b):
            leaks.append((t, s))
    record("C03", "Without signing in, no table shows a single row", not leaks, str(leaks) if leaks else f"{len(TABLES)} tables checked")

    s, b = call("POST", "/rest/v1/rpc/sync_heads", {})
    visible = [r for r in (b or []) if r.get("head", 0) != 0] if isinstance(b, list) else ["unexpected reply"]
    record("C04", "Without signing in, the 'anything new?' call reveals nothing", not visible, str(visible) if visible else "")

    s, b = call("POST", "/rest/v1/rpc/list_my_stores", {})
    record("C05", "Without signing in, no store names are listed", refused(s, b), f"HTTP {s}")

    # ---- Writing (TEST project only) ------------------------------------------
    if ENV == "test":
        probe = "00000000-0000-4000-8000-0000000000aa"  # obviously fake id
        s, b = call("POST", "/rest/v1/stores", {"id": probe, "name": "QA PROBE - should be refused"},
                    prefer="return=representation")
        record("C06", "Without signing in, a store cannot be created", s in (401, 403), f"HTTP {s}")

        s, b = call("POST", "/rest/v1/items",
                    {"id": probe, "store_id": probe, "name": "QA PROBE", "price_centavos": 1},
                    prefer="return=representation")
        record("C07", "Without signing in, an item cannot be added", s in (401, 403, 409), f"HTTP {s}")

        s, b = call("PATCH", "/rest/v1/items?id=neq.x", {"price_centavos": 1}, prefer="return=representation")
        record("C08", "Without signing in, prices cannot be changed", refused(s, b), f"HTTP {s}, rows changed: {len(b) if isinstance(b, list) else b}")

        s, b = call("DELETE", "/rest/v1/sales?id=neq.x", prefer="return=representation")
        record("C09", "Without signing in, sales cannot be deleted", refused(s, b), f"HTTP {s}, rows deleted: {len(b) if isinstance(b, list) else b}")

        s, b = call("POST", "/rest/v1/rpc/claim_store", {"p_store_id": probe})
        record("C10", "Without signing in, nobody can join a store", s in (401, 403, 404), f"HTTP {s}")

        s, b = call("POST", "/rest/v1/rpc/take_daily_snapshot", {})
        record("C11", "Without signing in, the nightly snapshot job cannot be triggered", s in (401, 403, 404), f"HTTP {s}")

        s, b = call("POST", "/rest/v1/store_members", {"user_id": probe, "store_id": probe},
                    prefer="return=representation")
        record("C12", "Without signing in, the membership list cannot be written to", s in (401, 403), f"HTTP {s}")

        s, b = call("POST", "/auth/v1/token?grant_type=password",
                    {"email": "nobody@example.invalid", "password": "wrong-password-qa"})
        record("C13", "A wrong email and password is refused", s in (400, 401), f"HTTP {s}")

print(f"Cloud project: {ENV}\n")
for cid, status, title, detail in results:
    print(f"{status:4}  {cid}  {title}" + (f"  [{detail}]" if detail else ""))
fails = sum(1 for r in results if r[1] == "FAIL")
if not schema_ready:
    print("\nThe project is not set up yet, so the remaining checks were skipped.")
print(f"\n{len(results) - fails} passed, {fails} failed")
sys.exit(1 if fails else 0)
