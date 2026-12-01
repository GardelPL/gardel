# Gardel TOML (`gtoml`)

A TOML reader and writer (Task H.13), in the subset `gardelc` reads in `Gardel.toml`. It reads with `gparse`'s `CURSOR`.

```toml
[dependencies]
gtoml = { path = "../gtoml" }
```

## Reading

`TOML.read(text: BYTES)` gives a `TOML_DOC` or a `TOML_ERROR`; `TOML.read_text(s)` reads a `STRING`. Reading is total: every text gives one or the other.

The subset:

- tables, `[name]`, and `key = value` lines under them; a key before the first table is refused;
- bare keys (ASCII letters, digits, `_`, `-`) and quoted keys, `"a b"`; no dotted keys;
- a value is a basic string, `"..."`, with TOML's escapes (`\b \t \n \f \r \" \\ \uXXXX \UXXXXXXXX`), or a table in line of basic strings, `{ path = "../x", as = "X" }`;
- comments, blank lines, and lines that end in LF or CRLF.

Anything else is refused: numbers, booleans, dates, arrays, literal and multi-line strings, arrays of tables, and nested tables in line. Each is left until a client needs it.

| Routine | Gives |
| :--- | :--- |
| `doc.tables` | the tables, in the order of the text |
| `doc.table(name)`, `doc.has(name)` | the table `name` |
| `doc.text_in(name, key)` | the string of `key` in table `name` |
| `table.entries`, `table.get(key)`, `table.text(key)` | its entries, a value, a string |
| `inline.pairs`, `inline.text(key)` | the same for a table in line |
| `TOML.write(doc)` | the document as text, which `read` reads back |

A `TOML_ERROR` has the byte `offset` where reading stopped and its `problem`, a `TOML_PROBLEM`: `NotUtf8`, `ControlCharacter`, `BadEscape`, `BadScalar`, `UnclosedString`, `ExpectedKey`, `ExpectedEquals`, `ExpectedValue`, `ExpectedEnd`, `ExpectedBracket`, `ExpectedBrace`, `DuplicateKey`, `DuplicateTable`, `KeyOutsideTable` or `TooLarge` (past 16 MiB). `TOML.line_of(text, offset)` counts its line from 1, and `TOML.message(text, e)` writes `line 3: a duplicate key`.

## What is proven

- **Total, with the error in the text.** Each reader gives an `Ok` cursor past where it started, or an error; so the loop over lines ends on `variant c.remaining`, and an error's offset is never past the end of the text.
- **No key twice, no table twice.** `TOML_TABLE`, `TOML_INLINE` and `TOML_DOC` each keep their keys distinct as an invariant, so a document that reads holds one value for each key.
- **A string fits where its text did.** No escape gives more bytes than it takes, so decoding needs no bound of its own.

## Tests

`tests/cases.txt` has the cases, which `gardelc test gtoml` runs: each document is written back, read again and written the same, and each error has its offset and line. `gardelc/tests/gtoml.rs` also checks that `gtoml` and `gardelc`'s own parser agree on every `Gardel.toml` in the repository and on texts each refuses: the same tables, keys and strings, or an error on the same line.
