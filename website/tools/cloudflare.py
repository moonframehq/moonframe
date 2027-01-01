#!/usr/bin/env python3
"""Lay out website/site for Cloudflare: one folder for each of the two hosts.

Netlify serves both hosts from one site with host rules in _redirects, which
Cloudflare's static assets do not have. This writes website/cloudflare/dist/site
(moonframe.dev) and website/cloudflare/dist/docs (docs.moonframe.dev), with the
_headers of netlify.toml. Run it after tools/downloads.py. See website/README.md.
"""

import pathlib
import re
import shutil
import tomllib

ROOT = pathlib.Path(__file__).resolve().parents[2]
SITE = ROOT / "website/site"
OUT = ROOT / "website/cloudflare/dist"

# The pattern library is not ready: off the site until it is.
DOCS_REDIRECTS = "/patterns / 302\n/patterns/* / 302\n"


def redirects(text):
    """The rules without a host, less Netlify's "!", and where /docs went."""
    rules = [re.sub(r"(\s\d{3})!\s*$", r"\1", line) for line in text.splitlines() if line.startswith("/")]
    docs = "https://docs.moonframe.dev"
    return "\n".join(rules + [f"/docs {docs}/ 301", f"/docs/* {docs}/:splat 301"]) + "\n"


def headers(config):
    # Netlify adds this one by itself.
    blocks = ["/*\n  Strict-Transport-Security: max-age=31536000\n"]
    for rule in config["headers"]:
        values = "".join(f"  {name}: {value}\n" for name, value in rule["values"].items())
        blocks.append(f"{rule['for']}\n{values}")
    return "\n".join(blocks)


def main():
    shutil.rmtree(OUT, ignore_errors=True)
    main_site, docs = OUT / "site", OUT / "docs"
    shutil.copytree(SITE, main_site, ignore=lambda folder, names: {"docs", "_redirects"} if folder == str(SITE) else set())
    shutil.copytree(SITE / "docs", docs, ignore=shutil.ignore_patterns("patterns"))
    shutil.copytree(SITE / "img", docs / "img")
    shutil.copy(SITE / "llms.txt", docs / "llms.txt")
    common = headers(tomllib.loads((ROOT / "netlify.toml").read_text()))
    (main_site / "_headers").write_text(common)
    (docs / "_headers").write_text(common)
    (main_site / "_redirects").write_text(redirects((SITE / "_redirects").read_text()))
    (docs / "_redirects").write_text(DOCS_REDIRECTS)


if __name__ == "__main__":
    main()
