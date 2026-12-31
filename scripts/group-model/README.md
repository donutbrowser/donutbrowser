# The model that sorts profiles into groups

It trains the boosted trees in `src-tauri/src/group_suggestions/weights.bin` and
measures them. It compiles the same engine as the app
(`src-tauri/src/group_suggestions/engine`), so a number here is what the app does.

```bash
cargo run --release -- train 45000             # new weights
cargo run --release -- test                    # every set
cargo run --release -- dump messy-open.txt     # every suggestion of one file
cargo run --release -- why "a title"           # the facts of each set of profiles
cargo run --release -- errors                  # invented workspaces with a wrong move
cargo run --release -- compare 20000           # trees, networks, and both
```

`src/messy.rs` invents workspaces as they grow: imports, logins, mail addresses,
order numbers. `src/generate.rs` invents tidy ones. The files in `test/` are
written by hand, and nothing is trained on them. No data is of a real person.

A move is right when the person who wrote the workspace put the profile in that
group. Of a group that is suggested in two halves, only the larger half is right.
A group with nothing right in it is junk. In an invented workspace `?` marks
profiles that somebody may sort or leave: no answer about them is wrong.

A new training is a new model, also from the same code: a few sums differ in
their last digit. To claim a new number, write a new file first. The name of a
file that is still closed has `closed` in it, and it is read only with `CLOSED=1`.

## Format

```text
%login = kestrel88 bo.wick
## title | names of the groups that exist
Shops< | Tidewear | US etsy.com* #tag @3
mail x120 | mail-{login}{d2}@example.com | example.com*?90 US/GB @{day9}
```

First the right group (`-`: none, `A/B`: two ways to sort, `<`: it is in there
already, `x120`: so many of them), then the name, then facts: a country of the
proxy, a site (`*` signed in, `^` start page), `#tag`, `@day` made, `~day`
opened, `note:`, `ext:`, `st:`, and `win`, `mac` or `lin`. `?90` is there for 90
of 100, and `US/GB` is one of the two. `{login}` takes a word of the list
`%login`, `{d2}` two digits, `{hex8}` eight signs, `{n3}` counts from 001, and
`{day9}` is one of the first nine days.
