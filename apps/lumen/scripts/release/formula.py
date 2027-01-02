"""Render the tap formula from the SHA256SUMS verified by release-product.yml."""
from pathlib import Path
import re
import sys


def formula(version, checksums):
    if not re.fullmatch(r"\d+\.\d+\.\d+", version):
        raise ValueError("expected a release version")
    sums = {name: digest for digest, name in (line.split() for line in checksums.splitlines())}

    def archive(target, indent):
        name = f"Lumen-{version}-{target}.tar.gz"
        digest = sums.get(name, "")
        if not re.fullmatch("[a-f0-9]{64}", digest):
            raise ValueError(f"missing or invalid checksum for {name}")
        url = f"https://github.com/moonframehq/moonframe/releases/download/lumen-v{version}/{name}"
        return f'url "{url}"\n' + " " * indent + f'sha256 "{digest}"'

    return f'''class Lumen < Formula
  desc "Coding agent for the terminal"
  homepage "https://moonframe.dev/lumen/"
  version "{version}"
  license "MIT"

  on_macos do
    {archive("universal-apple-darwin", 4)}
  end

  on_linux do
    if Hardware::CPU.arm?
      {archive("aarch64-unknown-linux-gnu", 6)}
    else
      {archive("x86_64-unknown-linux-gnu", 6)}
    end
  end

  def install
    bin.install "lm"
  end

  test do
    assert_equal "lm #{{version}}", shell_output("#{{bin}}/lm --version").strip
  end
end'''


if __name__ == "__main__":
    print(formula(sys.argv[1], Path(sys.argv[2]).read_text()))
