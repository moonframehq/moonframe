# Linked records in Simple

Use `record-database` for a local directory, sales pipeline or other small
set of related tables. Each instance owns its data. The window can also
own the data directly if it needs a report or custom actions.

## An editable sales window

The example uses sample data. Remove both `rows` lists to start empty.

```luau
local database = use "record-database"

local tables = {
    {
        key = "customers", label = "Customers",
        fields = {
            { key = "name", label = "Company" },
            { key = "city", label = "City" },
        },
        rows = {
            { id = "oak", name = "Oak Studio", city = "Paris" },
            { id = "pine", name = "Pine Books", city = "Lyon" },
        },
    },
    {
        key = "deals", label = "Deals",
        fields = {
            { key = "name", label = "Project" },
            { key = "customer", label = "Customer", ref = "customers", required = true },
            { key = "amount", label = "Value (€)", kind = "number", required = true },
            { key = "stage", label = "Stage", options = { "Estimate", "Won", "Lost" }, required = true },
            { key = "paid", label = "Paid", kind = "check" },
        },
        rows = {
            { name = "Menus", customer = "oak", amount = 480, stage = "Won", paid = true },
            { name = "Signage", customer = "oak", amount = 1200, stage = "Estimate" },
            { name = "Covers", customer = "pine", amount = 850, stage = "Won" },
        },
    },
}

return mod {
    view = function()
        return database { id = "studio", title = "Print studio", start = "deals", tables = tables }
    end,
}
```

Click a column to sort. Search matches displayed values, including
customer names. The count and numeric totals follow the filtered rows.

Open **Menus** and use the arrow next to Customer to open Oak Studio.
The related Deals button shows the two jobs linked to Oak. **New** in
that list fills in the customer. **Clear filters** returns to all deals.
The picker searches names and IDs, so two customers can have the same name.
Renaming one updates the joined value everywhere.

Edits stay in a draft until **Save** checks the entire row. **Cancel**
discards the draft. Save or cancel before following links. Deleting a
referenced customer is blocked. Reassign the linked deals, clear an
optional link or delete the deals first. There is no cascading deletion.

## Tables and keys

* Give the component an `id` and a list of `tables`. Optional `start` selects
  the initial table by key. Each table has a unique `key`, optional `label`,
  ordered `fields` and optional initial `rows`.
* Use 1–32 letters (ASCII), digits, underscores or hyphens for table keys,
  field keys and seed IDs. Field keys are unique within a table. `id` is
  reserved. Labels and choice strings are nonblank and at most 64 bytes.
* The first field is required plain text and names the record. Other fields
  accept `required = true`. Missing optional values are nil. A required
  checkbox accepts false. A required string must contain non-whitespace.
* Use `kind = "text"` (default), `"notes"` for multiline text, `"number"` for
  finite Luau numbers, or `"check"` for booleans. For a choice supply
  `options = { "Open", "Won" }`. For a foreign key supply `ref = "customers"`.
  Both store strings. Use only one of these two options per text field.
* Seed IDs must be unique within their table. Omit an ID to generate one.
  The database reserves `db-<digits>` for generated IDs and keeps a monotonic
  counter across deletions and restarts. References hold the target row's
  ID. Seed links can point forward to a table declared later.

## Use the same editor with a custom report

For a window that needs query results, keep the editor's state in the mod.
Reuse the `tables` definition above and replace its `return mod` block with
the following code. Use a single editor per mod with these messages and
input IDs. Draw `record-database` instances with different IDs for independent
editors. Each of those has its own state.

```luau
local make_store = use "record-db-store"
local make_editor = use "record-db-editor"
local store: any = make_store {}
local editor: any = make_editor {}

return mod {
    init = function(previous)
        return editor.init(previous, { start = "deals", tables = tables })
    end,
    update = editor.update,
    view = function(state)
        if state.fault then
            return editor.view(state)
        end
        local won, err = store.query(state.db, {
            from = "deals", join = { "customer" },
            where = { { key = "stage", value = "Won" } },
            sort = "amount", descending = true,
            group_by = "customer.city", sum = { "amount" },
        })
        local headline = if won then `Won €{won.totals.amount} across {won.count} jobs` else err
        return ui.column {
            grow = true,
            ui.text { headline, weight = "semibold", style = { padding = 12 } },
            editor.view(state, "Print studio"),
        }
    end,
}
```

The sample report counts two won jobs worth €1,330. This report supplies
its own filters, so searching the table leaves the headline unchanged.
The first result's `["customer.name"]` is Pine Books. The `customer` field
still holds `"pine"`.

## Store API

Load `store` as above. For a completely custom UI call
`store.open(previous, tables)` in `init`, keeping the returned database in
persisted state. Pass the previous database back on reload. On failure
keep the old snapshot and show the returned error. All calls return
`value, nil` on success or `nil, errorMessage` on failure. Use the write
functions in `update`. Treat the stored tables as private.

| Call | Result |
| --- | --- |
| `store.get(db, "customers", "oak")` | A copy of the record |
| `store.insert(db, "customers", { name = "June" })` | The new row with a generated `id` |
| `store.update(db, "customers", "oak", { name = "Oak Press" }, { "city" })` | The updated row. Unspecified fields stay as they were. An optional final list clears fields outside the patch |
| `store.delete(db, "customers", "oak")` | The deleted row if there are no surviving links to it |
| `store.query(db, spec)` | Detached `rows`, `count`, `totals` and `groups` |

A failed write leaves the database and ID counter unchanged. Set a reference
using an existing row's ID, such as `{ customer = created.id }`. The API
checks types strictly. Only the UI converts numeric text to numbers.

## Query options

| Key | Meaning |
| --- | --- |
| `from` | Required table key |
| `join` | List of reference field keys. Each looks up one target by ID and adds dotted columns such as `"customer.city"`. Missing optional references keep the source row by default. `inner = true` drops those rows |
| `where` | List of `{ key, op?, value? }` conditions, all of which must match. Use `eq` (default), `ne`, `lt`, `le`, `gt`, `ge` or `contains`. Omit value for nil equality or inequality. Match the column type. Booleans support equality and inequality |
| `search`, `search_in` | Text and a list of columns. At least one must contain the text. Search and `contains` use literal substrings and Luau lowercase folding |
| `sort`, `descending` | One column, ascending by default. Missing values sort last, ties by ascending ID. Without a sort, results follow insertion order |
| `sum` | List of distinct numeric columns. Totals use all matched rows, skipping missing amounts. An empty sum is zero |
| `group_by` | One column. Each entry in `groups` has `value`, `count` and `totals`. Groups follow first appearance in the sorted results. Missing values form one group |

Joins go one hop from a referencing row to each target. Start from deals
and group by `customer` to count jobs per customer. Customers without
jobs have no group. Query customers separately to include those with zero.

## Storage and limits

The host writes the component or mod state as a snapshot in the workspace's
SQLite store. Luau gets no SQL connection or file privileges. The parent
window and component ID identify the database. Keep both stable.
`rows` is read only on the first successful open, even if all records are
later deleted. Reordering or relabeling fields and adding optional columns
works on reopen. New tables added to an existing database start empty.
Removing tables or fields, changing field kinds or link targets, or making
existing values invalid blocks opening while preserving the saved snapshot.
Restore a compatible schema to reopen it. Moving the data into another
window or changing the component ID creates a separate store.

* Up to 8 tables, 10 fields per table, 16 choices per field and 500 rows
  across all tables. Each text value is at most 4,096 bytes. Stored row
  strings including IDs and references total at most 512 KiB.
* The editor shares the host's 10,000-value state budget with anything else
  you save in the same mod. Keep query results and helper functions out of
  persisted state. Compute results only for visible views.
* Numbers use Luau floating point. Use integer cents for exact currency
  within the safe integer range. A nonfinite sum reports an error.
* Each write validates one row. There are no multi-row transactions,
  concurrent writers, synchronization or automatic schema migrations.
