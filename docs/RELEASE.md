# Making a release

Cargo.toml holds the version. The build stamps it into Info.plist, and the About box and update check read it at compile time.

```sh
./scripts/release.sh
```

The script writes these files to `dist/release/`. The names stay the same across versions so that `releases/latest/download/` links keep working.

| File | Use |
|---|---|
| `PlausibleOS-arm64.dmg` | The download for people |
| `PlausibleOS-arm64.zip` | What the in-app updater fetches |
| `PlausibleOS-update.json` and `.sig` | Signed version, size and SHA-256 of the zip |
| `plausibleos.rb` | Homebrew cask pinned to this build |
| `SHA256SUMS` | Checksums of the files above |

## Credentials

Each one is optional. When one is missing the script still builds and prints what it skipped.

| Setting | Local | GitHub repository secret |
|---|---|---|
| Developer ID Application | Found in the keychain. `SIGN_IDENTITY` overrides it, and `-` forces ad-hoc. | `MACOS_CERTIFICATE_P12` (base64) and `MACOS_CERTIFICATE_PASSWORD` |
| Notarization | `NOTARY_PROFILE`, a `notarytool` keychain profile | `APPLE_ID`, `APPLE_TEAM_ID`, `APPLE_APP_PASSWORD` |
| Update signing key | `~/.config/plausibleos/update_ed25519.key`, or `UPDATE_SIGNING_KEY` | `UPDATE_SIGNING_KEY` |

Create the notary profile once. The command prompts for an app-specific password.

```sh
xcrun notarytool store-credentials plausibleos --apple-id YOU@example.com --team-id TEAMID
NOTARY_PROFILE=plausibleos ./scripts/release.sh
```

Back up the update signing key. Installed copies trust only its public half, which is `PUBLIC_KEY` in [src/update.rs](../src/update.rs). If you lose the private key, people have to download the next version by hand.

## Publishing

Pushing a tag that matches Cargo.toml starts [release.yml](../.github/workflows/release.yml). It tests, builds and attaches the files to a draft release.

```sh
git tag v0.1.0
git push origin v0.1.0
```

Check the draft, then publish it. Drafts are invisible to the updater. After publishing, copy `plausibleos.rb` from the release into `Casks/` in the Homebrew tap.
