# Homebrew release

**Date**: 2026-12-27
**Status**: Implemented. Automatic updates need the `HOMEBREW_TAP_TOKEN` secret.

Users install Skillshub from the [EYH0602/homebrew-tap](https://github.com/EYH0602/homebrew-tap) repository:

```bash
brew install EYH0602/tap/skillshub
```

The formula installs the binary from the GitHub Release, so users do not need Rust. It also installs Bash, Zsh and Fish completions.

## Supported platforms

| Platform            | Release target             | Notes                                                        |
| ------------------- | -------------------------- | ------------------------------------------------------------ |
| macOS Apple Silicon | `aarch64-apple-darwin`     | Uses the Git that comes with macOS                           |
| macOS Intel         | `x86_64-apple-darwin`      | Uses the Git that comes with macOS                           |
| Linux x86_64        | `x86_64-unknown-linux-gnu` | Needs glibc 2.39 or later; Homebrew installs Git and OpenSSL |

There is no Linux ARM binary, so Homebrew stops with an architecture error there. The glibc requirement comes from the `ubuntu-latest` runner that builds the release.

On Linux the formula uses `patchelf` to point the binary at Homebrew's OpenSSL.

## How a release updates the tap

The `homebrew` job in `.github/workflows/release.yml` runs after the GitHub Release is published:

1. It downloads the published archives and the release metadata.
2. `scripts/homebrew_formula.py` checks them and writes `Formula/skillshub.rb`.
3. If the formula changed, the job commits it and pushes to the tap.

The script stops with an error if the tag is not a stable `vX.Y.Z`, the release is a draft or prerelease, an archive is missing, a checksum differs from the one GitHub lists, or an archive holds anything other than the `skillshub` executable. A new release target must be added to the script by hand.

Running the job again is safe. It makes no commit if nothing changed, and it never replaces a newer version with an older one. Tags with a hyphen, such as `v2.0.0-rc.1`, skip the job.

A failure in this job does not affect the GitHub Release.

## Set up the token

Do this once, and again when the token expires:

1. Create a [fine-grained personal access token](https://github.com/settings/personal-access-tokens/new). Set the resource owner to `EYH0602`, the repository access to only `homebrew-tap`, and the **Contents** permission to **Read and write**.
2. Save it as a secret. The command asks for the value, so it stays out of your shell history:

   ```bash
   gh secret set HOMEBREW_TAP_TOKEN --repo EYH0602/skillshub
   ```

Only the push step of the job can read the token. Without it, the job fails when the formula needs an update.

## Recover from a failed update

If the token was missing or expired, set it and run the failed job again:

```bash
gh run list --repo EYH0602/skillshub --workflow release.yml
gh run rerun RUN_ID --failed --repo EYH0602/skillshub
```

To update the tap by hand, run this from the Skillshub repository with an account that can push to the tap:

```bash
TAG=v1.8.0
WORK=$(mktemp -d)
gh release view "$TAG" --repo EYH0602/skillshub \
  --json tagName,isDraft,isPrerelease,assets > "$WORK/release.json"
gh release download "$TAG" --repo EYH0602/skillshub \
  --pattern 'skillshub-*.tar.gz' --dir "$WORK/assets"
gh repo clone EYH0602/homebrew-tap "$WORK/tap"
python3 scripts/homebrew_formula.py --tag "$TAG" \
  --release-json "$WORK/release.json" --assets-dir "$WORK/assets" \
  --output "$WORK/tap/Formula/skillshub.rb"
git -C "$WORK/tap" add Formula/skillshub.rb
git -C "$WORK/tap" commit -m "Update skillshub to ${TAG#v}"
git -C "$WORK/tap" push
```

If a release is broken, publish a fixed version with a higher number. To go back at once, revert the commit in the tap; users who already upgraded must run `brew reinstall skillshub`.

## Test changes

```bash
python3 -m unittest discover -s scripts
brew install EYH0602/tap/skillshub
brew test EYH0602/tap/skillshub
brew audit --strict --online EYH0602/tap/skillshub
```

The script needs only the Python standard library. CI runs its unit tests.
