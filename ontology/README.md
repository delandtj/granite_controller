# Ontologies: Granite, the metal provider, and the bridge between them

Written 2026-12-03 against granite master 79c02c9 and
my_provider_compute_metal `development` bc6eb01.

These files say what the things in the two systems *are*: each concept,
what identifies it, what it relates to, what states it can be in, what
may be done to it, and who owns it. They are for an agent (or a person)
who has to integrate with a Granite controller, or change the Granite
driver in the metal provider, and should not have to read both
repositories first.

| File | Subject | Stance |
|---|---|---|
| [granite.md](granite.md) | A Granite controller as a client sees it | describes what is built |
| [metal-provider.md](metal-provider.md) | The metal provider (`my_provider_compute_metal`) | the concepts as they should be, each with what the code does today |
| [bridge.md](bridge.md) | How the two map onto each other | the integration contract in concept form |

Read `bridge.md` first if the task is the integration; it points into
the other two.

They do not replace the references. Routes, payload fields and timings
are in the Granite book (`site/src/integrating/`,
`site/src/reference/`); the provider's RPC is in its oschema files.
An ontology entry names the concept and points there.

## How an entry is written

Every concept is one section with the same rows:

| Row | Meaning |
|---|---|
| **Is** | One sentence. What the thing is, not what is done with it. |
| **Identity** | The key that names one instance, its form and range, and whether it can change. |
| **Also called** | Other words in use for the same thing. The heading is the word to use. |
| **Not** | What it is confused with. |
| **States** | The closed list of values, when it has states. |
| **Owner** | Who may change it. Everyone else reads. |
| **Bound to** | Where it lives: type, route or file. |
| **Today** | (provider file only) how the code carries the concept now, when that differs. |

After the concepts each file has: **Relations** (a table), **Verbs**
(what can be asked, with precondition, end state and whether repeating
it is safe), **Invariants** (numbered, each a sentence that is always
true), and **Vocabulary traps** (words with more than one meaning).

Words in the provider file that start with a capital (Machine, Outlet,
Feed) are concept names from that file, used with exactly that meaning.

## Pointers into the code

A pointer is `granite:<path>` or `metal:<path>`, optionally with
`:<line>`. `granite:` is this repository, `metal:` is the provider
repository. Line numbers are those of the commits named at the top and
will drift; the path is what counts.

`python3 tools/ontology_check.py` checks that every pointer still names
an existing file and that a line number is inside it. The provider
checkout is looked for in `~/Geomind/my_provider_compute_metal`, or give
`--metal <dir>`. Run it after a change in either repository; a pointer
that broke is a concept that moved.

## Keeping them true

- A change of a route, a verb, a state value or an ownership rule in
  the firmware changes `granite.md` in the same commit.
- `metal-provider.md` is a proposal from the Granite side. Its "Today"
  rows are observations of bc6eb01; its headings are suggestions. The
  provider's maintainers decide what they take.
- `bridge.md` changes when either side changes what it promises.

## For the metal provider's maintainers: loading these into hero_db

hero_db has an ontology layer (`hero_db/docs/content/06_features/03_ontology.md`,
loader in `hero_db/crates/hero_db_server/src/ontology/mod.rs`). An
ontology there is a TOML or JSON document with three lists, and it is
the schema of a property graph: it says which node types and edges are
allowed. It has no place for states, verbs or invariants, which is why
these files are markdown and the hero_db document is derived from them,
not the other way round.

Each file here is laid out so that the derivation is mechanical:

| Here | hero_db |
|---|---|
| a concept heading (`### Machine`) | `[[concepts]]`: `id` = the heading in snake_case, `name` = the heading, `description` = the **Is** row, `aliases` = the **Also called** row |
| a distinct value of the Edge column in the Relations table | `[[edges]]`: `id`, `name`, `description`, `directional = true` |
| a row of the Relations table | `[[relationships]]`: `source_concept`, `edge`, `target_concept`, `cardinality` (the table uses hero_db's four words: `one_to_one`, `one_to_many`, `many_to_one`, `many_to_many`) |

A minimal result looks like this:

```toml
[metadata]
name = "metal_provider"
version = 1
description = "Concepts of my_provider_compute_metal"

[[concepts]]
id = "machine"
name = "Machine"
description = "One physical computer on the segment that the provider can power and boot"
aliases = ["node", "LanNode"]

[[concepts]]
id = "outlet"
name = "Outlet"
description = "One switchable power output of a power source"

[[edges]]
id = "feeds"
name = "Feeds"
description = "The outlet is the power supply of the machine"
directional = true

[[relationships]]
source_concept = "outlet"
edge = "feeds"
target_concept = "machine"
cardinality = "one_to_one"
```

Load and use it:

```
GRAPH.ONTOLOGY.LOAD '<the document as JSON>'
GRAPH.ONTOLOGY.USE metal_provider
GRAPH.ONTOLOGY.STRICT ON
```

or over OpenRPC `ontology.load`, `ontology.use`, `ontology.strict` on
`/local/hero_db/api/ontologydb/rpc`.

Notes:

- The loader ignores tables it does not know (it already skips the
  `[filter_prompt]` table of the built-in ontologies), so a document
  may carry extra tables such as `[[states]]` or `[[invariants]]` for
  other readers without breaking the load. hero_db will not enforce
  them.
- In strict mode hero_db checks node type, edge type, the allowed
  source-edge-target pattern and cardinality on every graph write.
  That is enough to keep an inventory graph honest (no Machine fed by
  two Outlets); it does not check states.
- Load the three as three ontologies, or merge them into one named for
  the site. Only one ontology is active per database, so a graph that
  holds both Granite and provider nodes needs the merged one. The
  bridge's Relations table is what joins them.
