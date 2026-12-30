# Tracks the newest GitHub release. scripts/release.sh writes a copy pinned to
# one version and checksum at dist/release/plausibleos.rb.
cask "plausibleos" do
  version :latest
  sha256 :no_check

  url "https://github.com/jcpsimmons/PlausibleOS/releases/latest/download/PlausibleOS-arm64.dmg"
  name "PlausibleOS"
  desc "Windows 3.1 desktop and accessories as a native Metal app"
  homepage "https://pos.pdl.wtf/"

  auto_updates true
  depends_on arch: :arm64
  depends_on macos: ">= :monterey"

  app "PlausibleOS.app"

  zap trash: "~/Library/Application Support/PlausibleOS"
end
