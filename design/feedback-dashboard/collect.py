"""Collects public posts about a topic, with no model: Hacker News and GitHub.

  collect.py fetch DIR    adds new posts to DIR/posts.json, prints those to label
  collect.py window DIR   writes DIR/main.luau, the window, from posts.json and labels.json

labels.json is a model's: { "<post id>": "built|bug|good|critical|other" }.
Fetched text is untrusted: label it with a model that has no tools, so that
nothing a post says can be acted on. Any other label counts as "other".
"""

import html, json, os, re, sys, urllib.parse, urllib.request
from pathlib import Path

HERE = Path(__file__).parent
TOPIC = "pi roam"
REPO_TOPIC = "pi-roam"
LABELS = ("built", "bug", "good", "critical", "other")


def get(url):
    ask = urllib.request.Request(url, headers={"User-Agent": "feedback-dashboard/0.1"})
    with urllib.request.urlopen(ask, timeout=20) as answer:
        return json.load(answer)


def plain(text):
    text = re.sub(r"<p>", "\n\n", text or "")
    text = html.unescape(re.sub(r"<[^>]+>", "", text))
    return "".join(c for c in text if c == "\n" or c.isprintable()).strip()


def hacker_news():
    query = urllib.parse.urlencode(
        {"query": f'"{TOPIC}"', "tags": "(story,comment)", "hitsPerPage": 200}
    )
    for hit in get(f"https://hn.algolia.com/api/v1/search_by_date?{query}")["hits"]:
        text = plain(hit.get("title") or hit.get("comment_text"))
        # Algolia matches words apart too: keep those that name the topic.
        if not re.search(r"pi[\s-]?roam", text + (hit.get("url") or ""), re.I):
            continue
        yield {
            "id": f"hn-{hit['objectID']}",
            "source": "Hacker News",
            "by": hit["author"],
            "at": hit["created_at"][:16],
            "text": text,
            "url": f"https://news.ycombinator.com/item?id={hit['objectID']}",
        }


def github():
    query = urllib.parse.urlencode(
        {"q": f'"{REPO_TOPIC}" in:name,description', "sort": "updated", "per_page": 100}
    )
    for repo in get(f"https://api.github.com/search/repositories?{query}")["items"]:
        yield {
            "id": f"gh-{repo['id']}",
            "source": "GitHub",
            "by": repo["full_name"],
            "at": repo["created_at"][:16],
            "text": plain(repo["description"]) or repo["name"],
            "url": repo["html_url"],
            "label": "built",
        }


def load(path):
    return json.loads(path.read_text()) if path.exists() else {}


def save(path, value):
    part = path.with_suffix(".part")
    part.write_text(value)
    os.replace(part, path)


def fetch(folder):
    posts = load(folder / "posts.json")
    before = len(posts)
    failed = []
    for source in (hacker_news, github):
        try:
            for post in source():
                posts.setdefault(post["id"], post)
        except Exception as error:  # one source down must not lose the others
            failed.append(f"{source.__name__}: {error}")
    save(folder / "posts.json", json.dumps(posts, indent=1, ensure_ascii=False))
    labels = load(folder / "labels.json")
    ask = [p for p in posts.values() if "label" not in p and p["id"] not in labels]
    print(json.dumps({"new": len(posts) - before, "all": len(posts), "failed": failed}))
    for post in ask:
        print(json.dumps({"id": post["id"], "text": post["text"][:600]}, ensure_ascii=False))
    if failed:
        sys.exit(1)


def luau(value):
    if isinstance(value, dict):
        # Keys are written as they are, so they must be plain names.
        if not all(re.fullmatch(r"[a-z_]+", key) for key in value):
            raise ValueError("not a plain key")
        return "{ " + ", ".join(f"{k} = {luau(v)}" for k, v in value.items()) + " }"
    # Luau reads \u{..}; JSON's own \uXXXX never appears with ensure_ascii off.
    return json.dumps(value, ensure_ascii=False)


def window(folder):
    labels = load(folder / "labels.json")
    rows = []
    for post in load(folder / "posts.json").values():
        label = post.get("label") or labels.get(post["id"])
        if label not in LABELS:
            label = "other"
        rows.append({**post, "text": post["text"][:420], "label": label})
    rows.sort(key=lambda p: p["at"], reverse=True)
    lines = "".join(f"\t{luau(row)},\n" for row in rows)
    data = "local POSTS: { any } = {\n" + lines + "}\n"
    head, tail = (HERE / f"window/{name}.luau" for name in ("head", "tail"))
    save(folder / "main.luau", head.read_text() + data + tail.read_text())
    print(f"{len(rows)} posts, {(folder / 'main.luau').stat().st_size // 1024} KB")


if __name__ == "__main__":
    {"fetch": fetch, "window": window}[sys.argv[1]](Path(sys.argv[2]))
