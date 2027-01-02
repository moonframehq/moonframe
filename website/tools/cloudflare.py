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


def main():
    shutil.rmtree(OUT, ignore_errors=True)
    main_site, docs = OUT / "site", OUT / "docs"
    shutil.copytree(SITE, main_site, ignore=lambda folder, names: {"docs"} if folder == str(SITE) else set())
    shutil.copytree(SITE / "docs", docs, ignore=shutil.ignore_patterns("patterns"))
    shutil.copytree(SITE / "img", docs / "img")
    shutil.copy(SITE / "llms.txt", docs / "llms.txt")
    shutil.copy(SITE / "_headers", docs / "_headers")
    (docs / "_redirects").write_text(DOCS_REDIRECTS)


if __name__ == "__main__":
    main()
