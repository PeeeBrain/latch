# A Credential is a set of secrets, not a login

A Credential used to be a login: title, username, and password were all required. Users also keep secrets that have no login of their own, such as an Expo access token for an account that signs in through GitHub, or that sit beside a login, such as Hugging Face access tokens. Before this change they had to store those as fake logins with junk passwords, which VaultHealth then flagged as weak.

We decided that a Credential is a titled set of secrets. Username and password are optional slots. Custom Fields are labeled, always-concealed, single-line values. A Credential needs a title and at least one secret, either a password or a Custom Field. Enter in Browse copies the password, or the first Custom Field when there is no password. VaultHealth checks passwords only.

## Considered options

- **A separate "Secret" item type linked to a login.** Rejected. It needs a second result type, links between items, and rules for orphaned items. It also splits one service across two places.
- **A free-text Notes field.** Rejected. Copying one token would mean selecting part of the text, and ClipboardGuard cannot guard a partial copy.
- **Folding TOTP and the alias provider into Custom Fields.** Rejected. It would migrate every stored Credential and gain nothing users would notice.

## Consequences

- This is hard to reverse. Once Vaults hold Credentials without passwords, making the password required again would break them.
- The Vault data change is additive: Credentials gain a `fields` list that defaults to empty. Builds that write Custom Fields write Vault version `"3"`, and Access now refuses versions newer than it knows. Builds shipped before this one never checked the version. Downgrading to one of them opens the Vault and drops Custom Fields on the next save. We accepted that gap.
- The clipboard stays the only way a secret leaves Latch. Shell delivery, such as `export` lines, a CLI, or agent integration, would need IPC into the GUI's Session. That is a separate decision.
