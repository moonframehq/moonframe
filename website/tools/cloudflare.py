#!/usr/bin/env python3
"""Lay out website/site for Cloudflare: one folder for each of the two hosts.

Cloudflare's static assets have no host rules. This writes
website/cloudflare/dist/site (moonframe.dev) and website/cloudflare/dist/docs
(docs.moonframe.dev), which share the images and _headers. Run it after
tools/downloads.py. See website/README.md.
"""

import pathlib
import shutil

ROOT = pathlib.Path(__file__).resolve().parents[2]
SITE = ROOT / "website/site"
OUT = ROOT / "website/cloudflare/dist"

# The pattern library is not ready: off the site until it is.
DOCS_REDIRECTS = "/patterns / 302\n/patterns/* / 302\n"


def exact_first(text):
    """The rules with wildcards last: Cloudflare takes 100 dynamic ones, and
    counts every rule after the first wildcard, such as each /download/ link."""
    rules = [line for line in text.splitlines() if line.startswith("/")]
    return "\n".join(sorted(rules, key=lambda rule: "*" in rule.split()[0])) + "\n"


def main():
    shutil.rmtree(OUT, ignore_errors=True)
    main_site, docs = OUT / "site", OUT / "docs"
    shutil.copytree(SITE, main_site, ignore=lambda folder, names: {"docs"} if folder == str(SITE) else set())
    shutil.copytree(SITE / "docs", docs, ignore=shutil.ignore_patterns("patterns"))
    shutil.copytree(SITE / "img", docs / "img")
    shutil.copy(SITE / "llms.txt", docs / "llms.txt")
    shutil.copy(SITE / "_headers", docs / "_headers")
    redirects = exact_first((SITE / "_redirects").read_text())
    (main_site / "_redirects").write_text(redirects)
    # The initial site deploy can precede the CLI release. The product
    # workflow redeploys once the packages and Homebrew formula are out.
    if any(line.startswith("/download/lumen/notes ") for line in redirects.splitlines()):
        page = main_site / "lumen/install/index.html"
        page.write_text(page.read_text().replace("data-packages hidden", "data-packages")
                        .replace("data-preview>", "data-preview hidden>")
                        .replace('<details open id="source">', '<details id="source">'))
    (docs / "_redirects").write_text(DOCS_REDIRECTS)


if __name__ == "__main__":
    main()
