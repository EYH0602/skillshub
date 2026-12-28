# Homebrew distribution

## Background

Skillshub publishes three binary archives per GitHub Release, but users cannot install or upgrade through Homebrew. `EYH0602/homebrew-tap` is empty. The latest release is `v1.8.0`.

## Proposed solution

Maintain a binary formula in `EYH0602/homebrew-tap` using existing release archives for Apple Silicon, Intel macOS and x86_64 Linux. Bootstrap from v1.8.0, then update automatically after successful stable releases. Use a fine-grained `HOMEBREW_TAP_TOKEN` secret limited to Contents read/write on the tap; never store credentials in the repositories. Keep GitHub Release publishing independent of tap update failures.

## Implementation steps

1. Add a deterministic formula generator and unit tests in Skillshub. Verify archive names, version and SHA-256 checksums; reject missing targets. Include Git, shell completions and a version smoke test. Check unsupported architectures explicitly.
2. Verify v1.8.0 assets, generate `Formula/skillshub.rb`, add the tap README and validate the formula locally before publishing. Test `brew install EYH0602/tap/skillshub` and `brew test` without disrupting an existing installation.
3. Extend `.github/workflows/release.yml` with a post-release job using the same generator. Restrict token use to the tap, avoid downgrades on reruns and skip unchanged commits. Verify workflow syntax and exercise generation against the published release.
4. Update README.md and CLAUDE.md, document setup and recovery in docs/, remove this plan and run project tests.
