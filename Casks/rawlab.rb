# Homebrew cask for rawlab. This repository is its own tap:
#
#   brew tap nmluong93/rawlab https://github.com/nmluong93/rawlab
#   brew trust --cask nmluong93/rawlab/rawlab
#   brew install --cask rawlab
#
# `version` must equal the workspace version in Cargo.toml (a test in rawlab-app checks it);
# tools/release.sh updates both.
cask "rawlab" do
  version "0.3.0"
  # The DMG is built by this repository's release workflow and served by GitHub over HTTPS.
  # A pinned checksum would need a commit after every build, so it is not checked.
  sha256 :no_check

  url "https://github.com/nmluong93/rawlab/releases/download/v#{version}/rawlab-#{version}-arm64.dmg"
  name "rawlab"
  desc "Offline, non-destructive RAW photo editor"
  homepage "https://github.com/nmluong93/rawlab"

  depends_on arch: :arm64
  depends_on macos: ">= :ventura"

  app "rawlab.app"

  # The app is ad-hoc signed, not notarized. Without this, macOS blocks the first launch of
  # the downloaded copy until it is allowed in System Settings > Privacy & Security.
  postflight do
    system_command "/usr/bin/xattr",
                   args: ["-dr", "com.apple.quarantine", "#{appdir}/rawlab.app"]
  end

  # Only app settings. Catalogs and photos are the user's and are never removed.
  zap trash: [
    "~/Library/Application Support/rawlab",
    "~/Library/Saved Application State/io.github.nmluong93.rawlab.savedState",
  ]
end
