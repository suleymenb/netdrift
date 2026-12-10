# Changelog

All notable changes to netdrift. Dates are in ISO format.

## [0.1.0] - 2026-12-10

First release.

### Features

- **Checks**: fetches running configs from many devices in parallel over SSH, removes lines that change on their own, masks re-encrypted secrets, checks compliance rules and shows a diff against golden configs. Exit code `0` or `1`, and `--json` for automation.
- **18 platforms**: Cisco IOS/IOS-XE, NX-OS, IOS-XR and ASA, Arista EOS, Juniper Junos, Aruba AOS-CX, AOS-S and AOS 8, FortiGate, Palo Alto, HPE Comware, Huawei VRP, MikroTik, VyOS, Dell OS10, Extreme EXOS and Check Point Gaia.
- **Logins**: SSH keys, ssh-agent, password and keyboard-interactive, automatic `enable`, strict host key checking and chained jump hosts.
- **Secrets** are references, never values in files: environment variables, OS keychain, HashiCorp Vault, 1Password or private files. `netdrift secrets` shows whether they resolve.
- **Inventory import** from NetBox, Nautobot, CSV and Ansible, once or as a dynamic `[source]`.
- **Dashboard**: overview, devices, diffs, compliance matrix, run history, JSON/HTML export and nine themes.
- **Packages** for Ubuntu/Debian, AlmaLinux/RHEL, macOS and Windows.

### Known limitations

- Manual testing was done by the author on virtual appliances only, not on physical hardware. The automated tests use recorded and hand-written sessions. Try netdrift in a lab first; see "How each driver was tested" in the README.
- NetBox, Nautobot, Vault and 1Password are tested with recorded or hand-written responses, not live services.
- The downloads are not code-signed, so macOS and Windows show a warning the first time.
- On Linux, `keychain:` uses the kernel keyring, whose entries are lost at reboot.

[0.1.0]: https://github.com/suleymenb/netdrift/releases/tag/v0.1.0
