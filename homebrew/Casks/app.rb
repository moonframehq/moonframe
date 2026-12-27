# Template for the casks of the apps Moonframe's releases ship, one each in
# moonframehq/homebrew-tap. scripts/release/render-app-casks.py fills it in
# for each app with a [release] table.
#
# Apps with a command link their own name. The executable inside each
# bundle is called `moonframe`, as is the starter's.
cask "@TOKEN@" do
  version "@VERSION@"
  sha256 "@SHA256@"

  url "https://github.com/moonframehq/moonframe/releases/download/@RELEASE@-v#{version}/@ARCHIVE@-#{version}-universal-apple-darwin.dmg"
  name "@TITLE@"
  desc "@DESCRIPTION@"
  homepage "https://github.com/moonframehq/moonframe/tree/main/examples/@NAME@"

  auto_updates true
  depends_on macos: :ventura

  app "@TITLE@.app"@BINARY@
end
