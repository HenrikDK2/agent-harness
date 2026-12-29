"""One local page with every result: what was asked, before, after and the verdict."""

import html
from pathlib import Path

from repo import short


def page(repo, book):
    parts = []
    for task in sorted(book["tasks"], key=lambda each: -each.get("seen", 0))[:100]:
        if not task["landed"] and not task["after"]:
            continue
        views = "".join(f'<figure><figcaption>{label}</figcaption><img loading="lazy" src="{html.escape(Path(picture).as_uri())}"></figure>'
                        for label, group in (("Wanted", task.get("reference")), ("Before", (task["before"] or {}).get("pictures")),
                                             ("After", (task["after"] or {}).get("pictures"))) for picture in group or [])
        why = "; ".join(task["issues"][-1]) if task["issues"] else task.get("message", "")
        parts.append(f"<section><h2>{task['id']}. {html.escape(short(task['words'][0], 200))}</h2>"
                     f"<p><b class={task['state']}>{task['state']}</b> {html.escape(why)} <small>{' '.join(task['landed'])}</small></p>{views}</section>")
    (repo.home / "results.html").write_text("""<!doctype html><meta charset="utf-8"><meta http-equiv="refresh" content="60"><title>Results</title>
<style>body{font:16px system-ui;max-width:1400px;margin:2rem auto;padding:0 1rem;background:#16181b;color:#e8e6e1}h2{font-size:1.1rem}
section{border-top:1px solid #3a3d42;padding:1rem 0}figure{display:inline-block;width:32%;margin:0}img{width:100%}
b{color:#d9a441}.accepted{color:#6fbf73}small{color:#9a9a94}</style><h1>Results</h1>""" + "\n".join(parts))
