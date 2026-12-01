# Gardel command lines (`gcli`)

A command line's declaration, read against a program's `args` (Task H.13), with its usage text made from it.

```toml
[dependencies]
gcli = { path = "../gcli" }
```

## Declaring and reading

```eiffel
cli: CLI
  do
    CLI.make("serve", "Serves the files of a directory.")
      .required("root", "DIR", "the directory to serve")
      .option("port", "N", "the port, 8080 when not given")
      .flag("verbose", "log each request")
      .positional("name", "the site's name")
  end

init(args: SEQ[STRING]): STEP[SERVER]
  do
    match cli.parse(args)
      case Error(e) then Stop(e.exit_code, LIST.empty.prepend(Print(cli.complaint(e))))
      case Ok(a) then start(a.get("root"), a.value("port"), a.flag("verbose"))
    end
  end
```

| Declaration | On the command line |
| :--- | :--- |
| `flag(name, help)` | `--name` |
| `option(name, meta, help)` | `--name VALUE` or `--name=VALUE`, which may be left out |
| `required(name, meta, help)` | the same, which must be given |
| `positional(name, help)` | the next argument, which may be left out |
| `required_positional(name, help)` | the next argument, which must be given |

Positional arguments are taken in the order they are declared. An option is given at most once. `-h` and `--help` ask for the help, and after `--` every argument is positional. `parse_list` reads a `LIST[STRING]`.

A `CLI_ARGS` gives `get(name)`, the value of what must be given, `value(name)`, an `OPTION` for anything else, and `flag(name)`.

A `CLI_ERROR` is `HelpWanted`, `UnknownOption`, `MissingValue`, `FlagValue`, `Repeated`, `Unexpected` (a positional argument too many) or `Missing`. `e.exit_code` is 0 for the help and 2 for the rest, and `cli.complaint(e)` is the usage for the help, else what was wrong, then the usage:

```
serve: missing --root DIR

usage: serve --root DIR [--port N] [--verbose] [<name>]

Serves the files of a directory.

options:
  --root DIR
      the directory to serve
  ...
```

## What is proven

**What must be given is there.** `required` and `required_positional` ensure `needs(name)`, every declaration keeps what the one before it needs, and `parse` gives a `CLI_ARGS` that needs the same. A `CLI_ARGS` holds a value for each item it needs, as an invariant. So `get(name)`, which asks for `needs(name)`, returns a `STRING` with no `OPTION`, and the proof is the client's own, through the contracts. Calling `get` on an option that may be left out is refused.

## Tests

`tests/cases.txt` has the cases, which `gardelc test gcli` runs. `gardelc/tests/gcli.rs` also has a client that reads what must be given with `get`, and the claims about what may be left out that are refused.

## Known limits

- No short options other than `-h`, and no grouped flags (`-vq`).
- A value is text; a client reads a number with `NUMBER_TEXT.parse_nat`.
- Usage lines are not wrapped or aligned in columns.
