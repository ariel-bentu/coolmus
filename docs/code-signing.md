# Code signing policy

**Status: Coolmus releases are not signed yet.** We intend to use the free code signing for open-source projects provided by [SignPath.io](https://signpath.io), with a certificate by [SignPath Foundation](https://signpath.org), once the project is accepted. This page is the policy we follow, and will say when signed releases begin.

## What is signed

Only Coolmus's own program and its Windows installers (`coolmus.exe`, `…_x64-setup.exe`, `…_x64_en-US.msi`), built from the source in this repository. Every release is built from its `v…` tag by [GitHub Actions](../.github/workflows/release.yml) on GitHub's own machines, never on a developer's computer. The build runs all tests first and attaches the installers to a draft release.

## Roles

| Role | Who |
| --- | --- |
| Authors (may change the source) | [@ariel-bentu](https://github.com/ariel-bentu) |
| Reviewers (review every contribution from anyone else) | [@ariel-bentu](https://github.com/ariel-bentu) |
| Approvers (approve each release before it is signed) | [@ariel-bentu](https://github.com/ariel-bentu) |

Everyone with a role must use multi-factor authentication on GitHub and SignPath.

## Privacy

See the [privacy policy](privacy.md).

## Reporting a problem

If a release looks wrong or does something this project doesn't describe, please [open an issue](https://github.com/ariel-bentu/coolmus/issues).
