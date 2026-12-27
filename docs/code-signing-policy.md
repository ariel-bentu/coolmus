# Code signing policy

Coolmus is free and open-source software (MIT), developed in the open at
https://github.com/ariel-bentu/coolmus

## Current status

Release installers are **not yet code-signed**. Windows SmartScreen may warn
("Windows protected your PC") on first run; choose **More info → Run anyway**
only for installers downloaded from this repository's
[Releases](https://github.com/ariel-bentu/coolmus/releases) page.

You can always verify what you run: the full source is public, and Coolmus
can be built from source instead of using a prebuilt installer.

## Signing

We intend to sign Windows releases through the SignPath Foundation's free
code-signing program for open-source projects once the project meets its
adoption criteria. When signing is in place, this page will name the signing
provider and the certificate identity, and release notes will state that
installers are signed.

## Release integrity

- Official binaries are published only as GitHub Release assets in this
  repository. Binaries from any other source are not official.
- Auto-update packages are signed with the project's Tauri updater key;
  the app verifies update signatures before installing.

## Privacy

Coolmus works on files in your own folders and needs no account.
