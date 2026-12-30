# Homebrew cask for Halflight. This repository doubles as its tap:
#   brew install --cask divine-benevolence/halflight/halflight
# The release job updates version and sha256 when a new tag is published.
cask "halflight" do
  version "0.2.0"
  sha256 "c7762f5512e722124334675ae77614b566e935ebd273e3d8c5c67b4dcbcf74b9"

  url "https://github.com/divine-benevolence/halflight/releases/download/v#{version}/Halflight-mac.dmg"
  name "Halflight"
  desc "Brightness for every display, in the menu bar"
  homepage "https://github.com/divine-benevolence/halflight"

  livecheck do
    url :url
    strategy :github_latest
  end

  depends_on macos: ">= :ventura"

  app "Halflight.app"

  uninstall quit: "io.github.divine-benevolence.halflight"

  zap trash: [
    "~/Library/Application Support/io.github.divine-benevolence.halflight",
    "~/Library/Caches/io.github.divine-benevolence.halflight",
    "~/Library/LaunchAgents/Halflight.plist",
    "~/Library/Logs/io.github.divine-benevolence.halflight",
    "~/Library/WebKit/io.github.divine-benevolence.halflight",
  ]
end
