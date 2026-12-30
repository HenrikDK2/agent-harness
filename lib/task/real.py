"""What a picture may be used for. Agents match whatever picture they find, also one that the user wanted only for its mood, and what has to look real becomes a copy of a drawing."""

import hashlib
from pathlib import Path
import re
import urllib.request

from checks import IMAGE, keep_pictures
from repo import Stop, find, unjudged_plan
from workflows import flow

REAL = re.compile(r"photo-?\s?real|like (?:a |real )?photo", re.I)
WANT_PHOTO = ("This has to look real, so it needs a real PHOTO of such a thing, not a drawing, a render or our own picture. Search the web for one, close, in daylight, "
              "of ONE thing, open it, and give its address: --photo URL. A picture that the user sent for it: --like PATH. Flat by nature, as an icon or a map: --flat --like PATH")


def wants_real(book):
    return any(REAL.search(each) for each in book.get("always", []))


def content(file):
    return hashlib.sha1(Path(file).read_bytes()).hexdigest()


def feel(repo, args):
    """The user wants the mood of these pictures and nothing in them copied. So no agent gets them as something to match, whatever it is told."""
    if repo.worker_slot:
        raise Stop("Only the manager writes down what the user wants.")
    names = {}
    for name in args.pictures:
        path = Path(name).expanduser().resolve()
        found = [each for each in path.rglob("*") if IMAGE.fullmatch(each.name.replace(" ", "_"))] if path.is_dir() else [path] if path.is_file() else []
        if not found:
            raise Stop(f"There is no picture at {name}.")
        names |= {each.name: content(each) for each in found} | ({"/".join(path.parts[-2:]): ""} if path.is_dir() else {})
    with repo.book() as book:
        book.setdefault("feel", {}).update(names)
        again = []
        for task in [each for each in book["tasks"] if each["state"] not in ("accepted", "dropped")]:
            task["reference"] = [each for each in task.get("reference", []) if matchable(book, Path(each))]
            if used(book, task.get("brief") or "") and task["state"] != "running":
                task["brief"] = ""  # It does not start before somebody wrote it anew.
            if used(book, " ".join([task.get("brief") or "", task["proof"]])):
                again.append(str(task["id"]))
        wishes = [str(number) for number, each in enumerate(book.get("always", []), 1) if used(book, each)]
    print(f"Only for the feel from now on: {', '.join(names)}. Say in words what that feel is: agent task always \"...\"")
    if again:
        print(f"Task {', '.join(again)} still matches one of them. Tell the worker, and give it a new brief or proof.")
    if wishes:
        print(f"These standing wishes still name one: {', '.join(wishes)}. Write each anew, then: agent task always --drop N")


def used(book, text):
    return [name for name in book.get("feel", {}) if name in text]


def not_to_match(book, text):
    if names := used(book, text or ""):
        raise Stop(f"Nothing saved. The user wants only the feel of {', '.join(names)}: nobody matches, compares with or copies it. Say in words what you need from it, without its name.")


def matchable(book, file):
    return not file.is_file() or content(file) not in book.get("feel", {}).values()


def given(repo, book, task, args, words=""):
    """The pictures that this task has to look like. What has to look real is held against photos, and against what the user sent for it."""
    not_to_match(book, " ".join(args.like))
    real = flow(task)["needs"] == "picture" and wants_real(book) and not args.flat
    sent = lambda file: "attachments" in file.parts
    if real and any(not sent(Path(name).expanduser().resolve()) for name in args.like):
        raise Stop(f"Nothing saved. {WANT_PHOTO}")
    kept = keep_pictures(repo, " ".join([words, *args.like]), Path.cwd(), f"{task['id']}-reference{len(task.get('reference', [])) or ''}", lambda file: matchable(book, file) and (sent(file.resolve()) or not real))
    for url in args.photo:
        file = fetch(repo, url, f"{task['id']}-photo-{len(task.get('photos', [])) + 1}")
        task.setdefault("photos", []).append([str(file), url])
        kept.append(str(file))
    return kept


def fetch(repo, url, name):
    try:
        with urllib.request.urlopen(urllib.request.Request(url, headers={"User-Agent": "Mozilla/5.0 (compatible; agent-task)"}), timeout=30) as answer:
            kind, data = answer.headers.get_content_type(), answer.read(30_000_000)
    except (OSError, ValueError) as why:
        raise Stop(f"Nothing saved. That photo cannot be fetched: {why}. Take another one.")
    if not kind.startswith("image/"):
        raise Stop(f"Nothing saved. That address gives {kind}, not a picture. Give the address of the picture itself.")
    file = repo.home / "pictures" / f"{name}.{kind.removeprefix('image/').replace('jpeg', 'jpg').partition('+')[0]}"
    file.parent.mkdir(parents=True, exist_ok=True)
    file.write_bytes(data)
    return file


def proves(book, task):
    """Nobody makes a coast who cannot make a stone. Until one thing was accepted as real, only the first task that draws may go on, and all others that draw wait for it."""
    draws = lambda each: flow(each)["needs"] == "picture" and each["state"] not in ("accepted", "dropped", "asking")
    if not draws(task) or book.get("standard") or not wants_real(book):
        return []
    waits = lambda each: unjudged_plan(book, each) or any(find(book, key)["state"] not in ("accepted", "dropped") for key in [*each["needs"], *each.get("behind", [])])
    first = next((each for each in sorted(book["tasks"], key=lambda each: each["state"] == "open") if draws(each) and not waits(each)), task)
    return [] if first is task or task["state"] != "open" else [first["id"]]


def shown(task):
    """What a worker or a judge has to know about the pictures it gets."""
    lines = []
    if task.get("photos"):
        lines += ["Real photos: " + ", ".join(f"{file} (from {url})" for file, url in task["photos"]) + ". They say how REAL it has to look, in material, light, edges, wear and shadow. Its shape need not be the same."]
    if task.get("sent_pictures"):
        lines += ["The user sent these with their words. Read there whether one shows what is WRONG or what they want: " + " ".join(task["sent_pictures"])]
    return lines
