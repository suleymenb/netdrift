# Test fixtures

Recorded responses that let the tests run without the real services.

| Folder | What | Origin |
|---|---|---|
| `vault/` | Vault KV v2 read response | Written by hand from the Vault KV v2 API docs |
| `op/` | Fake `op` (1Password CLI) script | Mimics `op read` output and error text |
| `netbox/` | `GET /api/dcim/devices/` pages (NetBox 4.x shape, with `next` pagination) | Written by hand from the NetBox REST API schema; **not** captured from a live NetBox |
| `nautobot/` | `GET /api/dcim/devices/?depth=1` (Nautobot 2.x shape) | Written by hand from the Nautobot 2.x REST API schema; **not** captured from a live Nautobot |
| `import/` | CSV and Ansible (YAML + INI) inventories | Written by hand |

`{{BASE}}` in a fixture is replaced by the test server's URL, so the
pagination links point at it.
