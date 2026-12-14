# Todo API Example (`todo_api`)

A verified REST service with a state, on the [`grest`](../../grest) package: todos, created,
read, replaced and deleted over JSON, and kept in SQLite. The state is a
[`TODO_STORE`](src/todo_store.gdl) in memory, and each handler takes it and gives back the next
one with its answer. The database is where it is kept, through the `sqlite` service of
[`gsqlite_service`](../../gsqlite_service).

## The database

At start the service opens the database (made if it is missing), makes its two tables if they
are missing, `todos(id, title, done)` and `meta(next)`, the id the next todo gets, and loads
both into the store. A database it cannot open or read, or one holding a row that is not a
todo, stops it with exit status 1 and a line naming the cause, before it listens.

A request that changes the store (`POST`, `PUT`, `DELETE`) changes it at once, so the next
request sees the change, and sends its write; it is answered only when the write has
committed, so a `201` means the todo is on disk. A created todo and the next id are written in
one transaction, so a deleted id is not given again after a restart either.

- **`500`**: the write failed. Memory and disk now differ, so the service stops with exit
  status 1 after the answer, logging `severe: todo_api: a write to the database failed with
  code <c>; stopping`. On restart the store is loaded from the disk, which agrees with the
  answers given: every request answered `201`, `200` or `204` was written.
- **`503`** with `"the todos were not written in time"`: the write took more than 10 s. Its
  outcome is unknown; the service goes on, and the write commits or fails later (and a failure
  stops the service as above). `503` with `"too many writes wait"`: 32 writes already wait.

`GET` is answered from memory at once, so it may show a change whose write has not committed
yet.

| Request | Answer |
| :--- | :--- |
| `GET /todos` | `200`, every todo, in ascending order of id: `[{"done":false,"id":1,"title":"milk"}]` |
| `POST /todos` with `{"title":"milk"}` or `{"title":"milk","done":true}` | `201`, the todo with its new id |
| `GET /todos/:id` | `200`, the todo, or `404` |
| `PUT /todos/:id` with a todo | `200`, the todo as it now is, or `404` if there is none with that id |
| `DELETE /todos/:id` | `204`, or `404` |
| A body that is not JSON | `400`, `{"at":<byte>,"error":"invalid JSON body"}` |
| JSON that is not a todo | `400`: a title is a string of 1 to 200 bytes, and `done`, if given, a boolean |
| Another method on one of these paths | `405` |
| Any other path | `404` |

## What is proven

`gardelc --project examples/todo_api --strict` proves, with only the contracts of `grest`, `gsqlite_service`,
`ghttp` and `gjson`:

- **The store's invariant, after every request, whatever the requests were.** Each todo is kept
  under its own id, and no todo has an id at or past the next one, so a new todo never takes the
  id of another, even one that was deleted. The next id is at most 1000001; once no id is left,
  `POST` is a `507` and the store is unchanged. The invariant is a fact of every `TODO_STORE`, so
  `REST_SERVER[TODO_STORE]` holds one after each step without a proof in `grest`. It rests on
  `MAP`'s laws (what `get` says after a `put` or a `remove`).
- **Each todo** has an id from 1 to 1000000 and a title of 1 to 200 bytes.
- **What each change does.** `add` makes the new todo found, `replace` gives the todo its new
  `done`, and `remove` makes the id not found, and each leaves every other id as found or not
  found as it was.
- **The handlers.** `create_todo` moves the next id by one at most, and `update_todo` and
  `delete_todo` leave it alone. `PUT` replaces only a todo that is there.
- **The writes.** A write waits under the tag the server gave its request, and the reply to it
  answers that request only: `wake` answers no tag that has no write, and leaves the next id
  alone. At most 32 writes wait.
- **Loading.** A todo is loaded only when its id is below the next id and not taken, so the
  loaded store has the invariant too (`TODO_STORE.restored`).
- **The state a request leaves is the one its handler gave back,** from `REST_SERVER`'s
  contract, so the next request sees it.
- **The server's safety,** from `REST_SERVER`'s contract: each request is answered once, in
  order, at most 64 connections are open, and no connection gets more than 100 answers.

`cargo test --test todo_api` checks that a client proves the invariant and what each change
does through the contracts alone, and that claims past them are refused (that a store holds a
todo, that the ids below the next are all taken, that a delete moves the next id back, that a
delete removes every todo). It then runs a session over real sockets.

## Verify, build and run

From the repository root:

```powershell
gardelc --project examples/todo_api --strict
./build/todo_api_bin                # on port 8091, or $TODO_API_PORT; todos.db, or $TODO_API_DB
./build/todo_api_bin 9000           # on port 9000
./build/todo_api_bin 9000 my.db     # on port 9000, the todos kept in my.db
```

Each request is logged on standard error, as `info: POST /todos`. A run recorded with
`GARDEL_RECORD=<log>` replays with `GARDEL_REPLAY=<log>` without the database: the replies of
the `sqlite` service come from the log.

In another terminal:

```powershell
curl.exe -i -X POST --data '{\"title\":\"milk\"}' http://127.0.0.1:8091/todos
curl.exe -i http://127.0.0.1:8091/todos
curl.exe -i -X PUT --data '{\"title\":\"oat milk\",\"done\":true}' http://127.0.0.1:8091/todos/1
curl.exe -i -X DELETE http://127.0.0.1:8091/todos/1
```

## Known limits

- A failed write stops the service; it does not try again.
- `MAP` walks a list, so each request takes time linear in the number of todos, and
  `GET /todos` is a `500` once the todos' text is longer than a response holds (64 KiB, about
  1500 todos with short titles).
- `ghttp` knows no `PATCH`, so a change is a whole `PUT`.
