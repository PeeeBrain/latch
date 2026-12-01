# Custom Fields

A Credential can hold Custom Fields: labeled, always-masked, single-line secrets such as access tokens. The Edit form adds them with `Add field` after the other inputs and removes them with `Remove`; they keep the order they were added in. Username and password are optional, but a Credential needs a password or a Custom Field. Details lists each field masked with its own 10-second Reveal and Copy. Ctrl+K lists `Copy “‹label›”` for each field of the highlighted Credential; a Credential open in Details closes first, as Escape would. Enter copies the password, or the first field when there is no password, and the footer names exactly what Enter copies. A Credential without a username shows its field labels as its Browse subtitle.

## Sub-features

- `field-add` adds a label and masked value pair to the form and saves it.
- `field-remove` removes a pair; the rest keep their order.
- `field-only` saves a Credential with only a title and a Custom Field.
- `field-details` shows each field masked, reveals one at a time, and copies it.
- `field-actions` lists `Copy “‹label›”` in Ctrl+K; the filter finds it and Enter copies it. A `>` query hides the selection, so nothing is copied.
- `field-enter` makes Enter copy the first field when there is no password, and the footer says so.
- `field-subtitle` shows field labels in Browse when there is no username.

## How to get to it (user POV)

- Add: Ctrl+N or Ctrl+Shift+E, then Tab to `Add field` and Enter, or click it.
- Remove: Tab to a field's `Remove` and Enter, or click it.
- Copy: Enter on the Browse row or in Details; `Copy “‹label›”` in Ctrl+K; a field's `Copy` in Details.
- Reveal: a field's `Reveal` in Details.

## Driving it with verify.sh

Run at `720x640` so the whole form fits.

```text
unlock
add GitHub | octo@example.com | gh secret | github.invalid
# field-add: two fields on a login.
press ctrl-shift-e
expect page Edit
click add-field
expect focus field 5
type Read token
press tab
type hf_read_value
click add-field
expect focus field 7
type Write token
press tab
type hf_write_value
shot edit-two-fields
press ctrl-s
expect notice Saved to encrypted vault
expect vault-lacks hf_write_value
# field-only: no username, no password, one field.
press ctrl-n
type Expo
click add-field
type EAS token
press tab
type eas_secret_value
shot new-field-only
press ctrl-s
expect rows GitHub, Expo
# field-subtitle and field-enter.
type Expo
expect rows Expo
# The footer reads "Copy “EAS token”".
shot browse-field-only
press enter
expect clipboard eas_secret_value
press ctrl-shift-c
expect notice Nothing to copy
# field-details: masked, one reveal at a time.
press ctrl-a
type GitHub
press ctrl-k
type View selected credential
press enter
expect page Details
press enter
expect clipboard gh secret
# The footer reads "Copy password".
shot details-masked
click reveal-field-1
shot details-revealed
click copy-field-0
expect clipboard hf_read_value
# field-actions: Ctrl+K, "copy write" (no quotes needed), Enter.
press ctrl-k
type copy write
shot actions-filtered
press enter
expect clipboard hf_write_value
press escape
# field-remove: the remaining field keeps its place.
press ctrl-shift-e
expect page Edit
click remove-field-0
expect focus field 5
shot edit-removed
press ctrl-s
expect notice Saved to encrypted vault
# Enter copies the password first, so the next copy proves itself.
press enter
expect clipboard gh secret
press ctrl-k
type tok
shot actions-after-remove
press enter
expect clipboard hf_write_value
# field-actions: a `>` query hides the selection, so Actions copies nothing.
press escape
expect page Browse
press ctrl-a
type >lock
press ctrl-k
press ctrl-a
type tok
shot actions-command-mode
press ctrl-a
type copy
press enter
# A copy here would be the hidden username, octo@example.com.
expect clipboard hf_write_value
```

## Gotchas

- `expect focus field N` counts Edit inputs from Title (0); Custom Field pairs start at 5 (label) and 6 (value).
- Details numbers its buttons per Custom Field from 0: `reveal-field-0`, `copy-field-0`. The password keeps `reveal` and `copy`.
- An added pair left fully blank is dropped on save; a half-filled one is refused with the core's message.
- A clicked Details button keeps focus and owns Enter; check Enter's copy before clicking.
- `expect clipboard` sees Latch's test clipboard; the OS clipboard and its 30-second clear need a real run.
