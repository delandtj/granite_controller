# Ontology: the metal provider (`my_provider_compute_metal`)

Stance: a proposal from the Granite side. Each concept is written as
the thing it is; the **Today** row says how the code at `development`
bc6eb01 carries it. Where the two differ, that difference is one of the
warts listed at the end. Conventions are in [README.md](README.md).

Short forms used in pointers:

- `S/` = `metal:crates/my_provider_compute_metal_server/`
- `G/` = `metal:crates/my_granite_pdu_lib/`
- schema = `metal:crates/my_provider_compute_metal_server/oschema/provider/provider.oschema`

Scope: the provider on one router and what it powers and boots. The
broker's market (contracts, credit) and the user's client are named
only where they touch a machine.

## The model in six sentences

A **Provider** serves one **Segment**, the LAN behind one router. On it
are **Machines**, each known by its MAC. A machine gets its power from
one **Outlet** of a **Power source**; that pairing is a **Feed**. The
provider changes a machine's power only through its feed, and decides
what it boots through its **Boot assignment** to an **Image** from the
**Catalog**. A **Broker** may hold a **Claim** on a machine, which says
who may use it and nothing about what it boots. A **Scan** is the
procedure that discovers machines and proves feeds.

## Concepts

### Provider

| | |
|---|---|
| **Is** | The service on a router's Hero box that powers and boots the machines of one segment. |
| **Identity** | Its name, which is also the router's name at the administrator. One per segment. |
| **Owner** | The router's owner (the Administrator). |
| **Today** | `ProviderConfig`, a singleton row; `broker_origin` is derived as the first broker of a list (`S/src/store.rs:97`). |

### Segment

| | |
|---|---|
| **Is** | The LAN behind one router: its address range, the router's address, the range kept for virtual machines. |
| **Identity** | The provider's; a provider has exactly one. |
| **Not** | The Inventory. The segment is the network; the inventory is what is on it. |
| **Today** | Fields of `LanPlan` (schema :23), mixed with the lists of machines and power sources. |

### Inventory

| | |
|---|---|
| **Is** | The durable list of what the provider has been told or has found: power sources, machines, and feeds. |
| **Identity** | One per provider. |
| **Also called** | the plan; "the wiring" |
| **Not** | Machine state. The inventory says what exists and how it is wired; what a machine boots and who holds it is elsewhere. |
| **Owner** | The administrator adds power sources; the scan adds machines and feeds. "Forget" empties it. |
| **Today** | `LanPlan`, stored as one JSON string `plan_json` inside the config row, with hand-written migration of old field names (`S/src/store.rs:50`, `S/src/store.rs:105`). |

### Power source

| | |
|---|---|
| **Is** | A device on the network that can switch power to machines outlet by outlet. |
| **Identity** | Its MAC (what does not change). A name is a label a person may change. Its address is where to reach it today. |
| **Also called** | PDU; for kind `granite`, a controller |
| **Not** | A power strip only. A Granite controller is a power source whose outlets also press buttons. |
| **States** | reachable or not; credentials accepted or not (two different facts). |
| **Owner** | The administrator. |
| **Today** | `LanPdu` (schema :13), identified by `name`. The same device is keyed four ways: by name in the plan, by IP for the wire lock (`S/src/pdu.rs:439`), by host:port in the Granite library's lock (`G/src/client.rs:100`), by (name, index) in the event cache (`S/src/pdu.rs:899`). A rename rewrites every machine row by hand (`S/src/pdu.rs:1396`). |

### Power source kind

| | |
|---|---|
| **Is** | The family of a power source, which fixes how it is spoken to and what its verbs mean. |
| **Identity** | A closed list: `netio`, `racktivity`, `granite`, and `fixture` for tests. |
| **States** | Each kind declares its **capabilities**: can it shut a host down gracefully (granite), does it cycle inside the device (all), does `off` leave standby power (granite), can it report which machine is on which outlet (granite, through its switch), can it meter. |
| **Not** | A string to compare against. Code that needs to behave differently asks for a capability, not for the kind's name. |
| **Today** | `LanPdu.kind: str`. Selection is a string match (`S/src/pdu.rs:577`); an unknown or empty kind silently becomes NETIO (`S/src/pdu.rs:627`). `is_granite` is string equality (`S/src/pdu.rs:35`), asked in seven places of the scan and the walk (`S/src/scan.rs`, `S/src/walk.rs:316`). No trait: a private enum `Drv` (`S/src/pdu.rs:39`). |

### Credential profile

| | |
|---|---|
| **Is** | The secret that opens every power source of one kind. |
| **Identity** | The kind. One profile per kind, not per device. |
| **Owner** | The box's secret store; written by the administrator. |
| **Today** | Box secrets `PDU_USER`/`PDU_PASS`, `PDU_SNMP_*`, `PDU_GRANITE_TOKEN` (`S/src/secrets.rs:233`), read on every call. As designed. |

### Outlet

| | |
|---|---|
| **Is** | One switchable power output of a power source. |
| **Identity** | (power source, outlet number), numbered from 1. For kind `granite` the outlet number is the Granite node id. |
| **Also called** | port (in `port_on`); for Granite, a node |
| **Not** | A machine. An outlet exists with nothing plugged in. Not a TCP port, a switch port or a router interface. |
| **States** | `on`, `off`, `unknown`. These are **observed** values, each with the time it was read. An outlet the provider has just commanded and not yet read back is "commanded on", which is a different fact. |
| **Owner** | The power source. The provider commands it. |
| **Today** | Never stored: read model `PduOutlet` (schema :329), index `i64` in Rust and `u16` in the schema. `NodeView.power` is documented "outlet state (never inferred)" (schema :360), yet "on" is announced after a blind sleep in `S/src/pdu.rs:1144` and `S/src/pdu.rs:1199`. |

### Feed

| | |
|---|---|
| **Is** | The fact that one outlet is the power supply of one machine. |
| **Identity** | (outlet, machine). A machine has at most one feed; an outlet feeds at most one machine. |
| **Also called** | the wiring; the pairing |
| **States** | `assumed` (someone said so, or a power source reported it) or `proven` (the scan cycled the outlet and saw that machine start), with when and by what. |
| **Owner** | The scan proves it; an administrator may state it. |
| **Today** | Not a thing of its own: two fields on the machine row, `pdu: str` (the power source's name) and `pdu_outlet` (0 means none), plus `proven` (schema :7). The reverse question "what does this outlet feed" is a linear search (`S/src/pdu.rs:992`). |

### Machine

| | |
|---|---|
| **Is** | One physical computer on the segment that the provider can power and boot. |
| **Identity** | The MAC of its boot interface, lower case. Stable. Its name (`N1`, `N2`, ...) is a label given by the scan; its IP address is a lease. |
| **Also called** | node (everywhere in the code and RPC) |
| **Not** | A Granite node. A Granite node is an Outlet; the machine is what is plugged into it. |
| **States** | See Machine stage. |
| **Owner** | The provider. |
| **Today** | Three types for one thing: `LanNode` (the plan row, schema :3), `NodeRecord` (the stored state, schema :156), `NodeView` (the join shown to clients, schema :354). The record copies the plan's name and address (`S/src/store.rs:686`). |

### Machine facts

| | |
|---|---|
| **Is** | What a machine reported about itself the last time it booted the discover role: cores, memory, disks. |
| **Identity** | The machine's. |
| **Owner** | The machine reports; the provider stores. |
| **Today** | Fields of `NodeRecord`. |

### Boot assignment

| | |
|---|---|
| **Is** | What a machine will do the next time it starts: which image, and in which way. |
| **Identity** | The machine's; exactly one. |
| **States** | The way is one of: run from RAM, install to disk, boot from disk, wipe, recovery, discover, network first, or **wait** (nothing assigned: the machine asks again every minute). |
| **Also called** | boot mode; "hold" for the wait case |
| **Not** | A Claim. Waiting says the machine has nothing to boot; it says nothing about who may use it. |
| **Owner** | Whoever holds the claim, else the provider. |
| **Today** | `NodeRecord.mode: BootMode` (schema :91, value `hold` for waiting) and `boots` (an image label, empty for waiting). Stored as a `String`, an enum on the wire (`S/src/store.rs:603`). `node_hold` sets the waiting mode and takes a broker's claim in one call. |

### Claim

| | |
|---|---|
| **Is** | A broker's exclusive right to use one machine, taken and given back. |
| **Identity** | (machine, broker). At most one per machine. |
| **Also called** | hold; `held_by`; reserve (the broker-side RPC) |
| **Not** | A Boot assignment. Not an Address reservation. |
| **States** | free, held by broker B. |
| **Owner** | Brokers take and give back; the provider records. |
| **Today** | `holds.json` through `herolib_provider::holds` (`S/src/claim.rs`); the wire still shows it as `NodeRecord.held_by`, computed (`S/src/store.rs:767`). Taken through `ReserveService.reserve` (`metal:crates/my_provider_compute_metal_server/oschema/reserve/reserve.oschema`). |

### Address reservation

| | |
|---|---|
| **Is** | A fixed DHCP lease for one MAC in the segment's VM range. |
| **Identity** | The MAC. |
| **Also called** | reservation; `lease_reserve` |
| **Not** | A Claim. Unrelated to brokers. |
| **Today** | `Reservation{mac, ip, owner}` (schema :41). Shares the word "reserve" with the broker's claim. |

### Machine stage

| | |
|---|---|
| **Is** | Where a machine is between "found" and "running what it was assigned". |
| **Identity** | The machine's; derived, never set directly. |
| **States** | Should be a closed, named list with the rule for each. |
| **Today** | `NodeView.stage: str`, values explained in a schema comment (schema :353), computed in one function from five booleans (`S/src/rpc/provider_impl.rs:307`). |

### Image and Catalog

| | |
|---|---|
| **Is** | An **Image** is something a machine can boot, kept on a hub. The **Catalog** is the set of images this provider can boot. `metal` is the provider's own image and is always there. |
| **Identity** | The image's label in the catalog. |
| **States** | An image's local copy: absent, copying, present. |
| **Owner** | The administrator. |
| **Today** | `CatalogEntry` (schema :48); the copy state is a string (schema :72). |

### Power request

| | |
|---|---|
| **Is** | One request to change a machine's power. |
| **Identity** | The request; it is about one machine and reaches it through its feed. |
| **States** | See the Verbs table. Its result is one of: done and observed, done but not yet observed, refused, failed, unknown. |
| **Today** | `PowerAction` (`On`, `Off`, `Cycle`) on `power(PowerReq{mac, action})` (schema :236), and a second, different `PowerReq{mac, on: bool}` for brokers (reserve schema :25). All errors become `RpcError`, mostly `internal("pdu: ...")` (`S/src/pdu.rs:512`). |

### Scan

| | |
|---|---|
| **Is** | The procedure that fills the inventory: it finds machines and proves feeds by cycling one outlet at a time and watching which machine then asks to boot. |
| **Identity** | One at a time per provider. |
| **States** | Should be a closed list of phases, and per outlet a closed list of results. |
| **Not** | A concept that owns data. Its results are Machines and Feeds; the scan itself is only a run. |
| **Today** | `ScanView` (schema :640): `phase` a string, `steps[].key` strings, `ScanOutlet.state` one of 13 strings in a comment (schema :593). |

### Broker, Administrator

| | |
|---|---|
| **Is** | A **Broker** rents the provider's machines out and holds claims. An **Administrator** is a router key allowed to change the provider. |
| **Identity** | Broker: its origin URL. Administrator: a 64-hex router key. |
| **Today** | `BrokerView` (schema :770), `Administrators` (schema :749). |

### Setup

| | |
|---|---|
| **Is** | Turning a router into a provider. |
| **States** | Should be: which steps are done, which is next. |
| **Today** | Only a procedure: part names in `metal:flows/provider_setup.hflow`. No stored state says how far a router got. |

## Relations

| Source | Edge | Target | Cardinality | Note |
|---|---|---|---|---|
| Provider | serves | Segment | one_to_one | |
| Provider | keeps | Inventory | one_to_one | |
| Inventory | lists | Power source | one_to_many | |
| Inventory | lists | Machine | one_to_many | |
| Power source | is_of_kind | Power source kind | many_to_one | |
| Power source kind | opened_by | Credential profile | one_to_one | |
| Power source | has_outlet | Outlet | one_to_many | |
| Outlet | feeds | Machine | one_to_one | the Feed; zero or one each side |
| Machine | has_facts | Machine facts | one_to_one | |
| Machine | has_assignment | Boot assignment | one_to_one | |
| Boot assignment | boots | Image | many_to_one | none when waiting |
| Catalog | offers | Image | one_to_many | |
| Broker | claims | Machine | one_to_many | at most one broker per machine |
| Machine | has_reservation | Address reservation | one_to_one | VMs only |
| Power request | is_for | Machine | many_to_one | |
| Power request | acts_on | Outlet | many_to_one | through the Feed |
| Scan | proves | Feed | one_to_many | |
| Scan | finds | Machine | one_to_many | |
| Administrator | administers | Provider | many_to_many | |

## Verbs

On a machine (the provider resolves the feed):

| Verb | Asks for | Depends on the kind | Repeat |
|---|---|---|---|
| power on | The machine running. | strip: outlet on. granite: rail on and a button press if needed. | safe |
| power off | The machine not running. | strip: power cut at once. granite: an operating-system shutdown, standby power stays, can take minutes. | safe |
| power cycle | Power removed and restored. | Should always run inside the power source, so that a machine the provider depends on cannot stay dark. | not safe without reading first |
| cut power | Power gone now, no shutdown. | strip: same as power off. granite: a separate verb. | safe |

"Power off" and "cut power" are two requests. On a strip they happen to
be the same act; on Granite they are not, and the caller must be able
to say which it means.

On an outlet directly (administrator, scan): on, off, cycle, read.
On a power source: add, rename, remove, reach, read its outlets, meter.
On a machine: assign an image and way, wipe, forget.
On a claim: take, give back.

## Invariants

- **P1** A machine is its MAC. Name and address may change without it
  becoming another machine.
- **P2** A power source is its MAC. Renaming it or moving its address
  changes no feed.
- **P3** An outlet feeds at most one machine and a machine is fed by at
  most one outlet.
- **P4** The provider changes a machine's power only through its feed.
  A machine with no feed cannot be powered.
- **P5** A power state shown to a client is either read from the power
  source, with its time, or marked as commanded and not yet read.
- **P6** A claim and a boot assignment are independent. Taking a claim
  changes no assignment unless the caller asks.
- **P7** Kind-specific behaviour is chosen by a capability of the kind.
  An unknown kind is an error, never a default.
- **P8** One credential profile per kind.
- **P9** A cycle is one request to the power source. The provider never
  builds it from off, sleep, on when the source can do it.
- **P10** One request at a time per power source, keyed by the power
  source's identity.

## Vocabulary traps

| Word | Meanings today | Use |
|---|---|---|
| node | A machine (`LanNode`, `NodeRecord`); and, in the Granite library, a Granite node, which is an outlet (`G/src/model.rs:48`). | Machine / Outlet. |
| hold | The boot mode "wait"; and a broker's claim. | Waiting / Claim. |
| reserve, reservation | A DHCP lease for a VM (schema :41); and a broker taking a machine. | Address reservation / Claim. |
| port | The power source's TCP port (schema :17); a router interface name (schema :362); an outlet number (`S/src/pdu.rs:79`); a switch port (`G/src/model.rs:121`). | Always qualified. |
| plan | The segment, plus the inventory, plus the feeds. | Segment / Inventory / Feed. |
| off | Cut power (strip); shut the host down (granite). | Power off / cut power. |
| cycle | Off, 5 s sleep in the provider, on (`S/src/pdu.rs:694`); the strip's own short-off (`S/src/pdu.rs:98`); Granite's `cycle` job (`S/src/pdu.rs:685`). | One meaning: P9. |
| PowerReq | Two different types with one name. | |

## Warts: where the code is a procedure and the concept is missing

Each is a "Today" row above, gathered. Observations of bc6eb01, not
instructions.

1. **The feed is not a thing.** It is two fields on a machine and a
   linear search. Everything about wiring (proof, time, by whom) has
   nowhere to live.
2. **A power source has four keys** (name, IP, host:port, name+index)
   and no identity. A rename is a hand-written rewrite.
3. **The kind is a string**, an unknown one silently becomes NETIO, and
   Granite is special-cased by name in seven places instead of by
   capability.
4. **One word, two concepts**: node, hold, reserve, port, plan, cycle,
   `PowerReq` (table above).
5. **`off` means two different things** under one `PowerAction::Off`,
   and the caller cannot say which it wants.
6. **States are strings in comments**: machine stage, scan phase, the
   13 outlet scan results, image copy state. The stage is recomputed
   from five booleans.
7. **Observed and commanded power are mixed.** The schema promises
   "never inferred"; two paths announce "on" after a sleep.
8. **One machine, three types** (plan row, record, view) with name and
   address copied between them, and `mode` a string in the store and an
   enum on the wire.
9. **The inventory is an opaque JSON string** with ad hoc migration.
10. **Setup has no state**, only flow step names.
11. **Two providers drift apart.** The minimal server
    (`metal:crates/my_provider_compute_metal_minimal_server/src/metal/pdu.rs`)
    has no `granite` kind, no certificate pin and no `proven`.
12. **Documents and code disagree.** The concepts page says a PDU is
    "NETIO or Racktivity" and that the record says who holds a machine
    (`metal:docs/my_provider_compute_metal_manual/03_concepts.md`). The
    Granite spec
    (`metal:docs/my_provider_compute_metal_specs/10_provider/06_granite.md`)
    describes reboot detection by `uptime_s` and the use of
    `node_mismatch`, neither of which is in the code, and says the
    per-address wire lock serialises Granite calls, which the code
    bypasses (`S/src/pdu.rs:459`).
13. **Dead fields on the wire**: `copy_blocks_*` (always 0),
    `has_token` (always false), `announce_secret` (deprecated).
