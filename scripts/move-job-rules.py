"""Preview exact excerpts from old GucciBot jobs. Quit GucciBot before applying on macOS.

python3 scripts/move-job-rules.py settings.json plan.json [--apply]
The plan maps each bot ID to {"job": "Cook. Never fry.", "move": ["Never fry."]}.
Keep both files private. The app observes the edited profiles for sync on startup.
"""

import argparse
import json
import os
from pathlib import Path
import subprocess
import tempfile
import time
import uuid


def preview(settings, plan):
    bots = {bot["id"]: bot for bot in settings["bots"]["bots"]}
    for key, entry in plan.items():
        bot = bots[key]
        job = bot["job"]
        if job != entry["job"]:
            raise ValueError(f"{bot['name']}'s job changed. Review it again.")
        rules = bot.setdefault("rules", [])
        print(f"\n{bot['name']}")
        for text in entry["move"]:
            if not text.strip() or text != text.strip() or job.count(text) != 1 or len(text) > 500:
                raise ValueError("Choose one unique excerpt of up to 500 characters.")
            if any(rule["text"] == text for rule in rules):
                raise ValueError("This rule already exists.")
            before, after = job.split(text)
            if before.endswith(" ") and after.startswith(" "):
                after = after[1:]
            job = (before + after).strip()
            print("  Move:", text)
            rules.append(dict(id=str(uuid.uuid4()), text=text, isOn=True,
                              addedBy={"type": "user"}, addedAt=time.time_ns() // 1_000_000))
        bot["job"] = job
        print("  Keep as job:", job)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("settings", type=Path)
    parser.add_argument("plan", type=Path)
    parser.add_argument("--apply", action="store_true")
    args = parser.parse_args()
    path = args.settings.resolve()
    original = path.read_bytes()
    settings = json.loads(original)
    preview(settings, json.loads(args.plan.read_bytes()))
    if not args.apply or input("Move exactly these excerpts to enabled rules? Type yes: ") != "yes":
        return
    if subprocess.run(["pgrep", "-x", "GucciBot"], stdout=subprocess.DEVNULL).returncode != 1:
        raise SystemExit("Quit GucciBot first.")
    backup = path.with_name(f"{path.name}.{time.time_ns()}.bak")
    with backup.open("xb") as out:
        os.fchmod(out.fileno(), 0o600)
        out.write(original)
        out.flush()
        os.fsync(out.fileno())
    print("Backup:", backup)
    with tempfile.TemporaryDirectory(dir=path.parent) as folder:
        new = Path(folder) / path.name
        new.write_text(json.dumps(settings, indent=2, ensure_ascii=False))
        new.chmod(0o600)
        if path.read_bytes() != original:
            raise SystemExit("Settings changed. Review the moves again.")
        new.replace(path)


if __name__ == "__main__":
    main()
