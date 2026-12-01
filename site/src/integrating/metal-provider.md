# The metal provider

The first client of this contract is the metal provider
(`my_provider_compute_metal`). It drives a Granite controller as a PDU
of kind `granite`, through a `my_granite_pdu_lib` that lives in the
provider's repository next to its NETIO and Racktivity libraries. This
page is what that library and the people who run the provider need to
know beyond the other pages of this part.

## How a Granite PDU differs

| | NETIO / Racktivity | Granite |
|---|---|---|
| Outlet | outlet index | node id `1`..`64` |
| `port_on` | relay on | `on`: rail on, then the machine's power button if it stays dark |
| `port_off` | relay off | `off`: an ACPI shutdown by the power button, then a hold and a cut if the machine does not stop (up to `t_soft_off_s` + 12 s, 132 s by default) |
| `port_cycle` | in the device | `cycle`, in the controller: one request, the machine cannot stay dark |
| Reply | the state | `accepted` and a job number; the outcome is polled from the node's `last_job` ([Driving power](power-driver.md)) |
| Credentials | one profile per kind | one API token per kind, installed on every controller with `PUT /api/v1/security/tokens/<name>` ([Connecting](overview.md#connecting)) |
| Network | on the LAN | on the site's management VLAN, reached through the router ([Site network](site-network.md)) |

## Rules for the provider

- **Use `port_cycle` for the Power scan.** An `off` / `on` pair takes
  minutes per outlet on a Granite frame, because `off` waits for the
  operating system. One `cycle` per outlet, one outlet at a time, also
  spreads the inrush.
- **Never write the block switch.** The controller owns it. The
  provider reads which MAC sits on which switch port from the
  controller ([The block switch](switch.md)) and sees a flat LAN.
- **Cold start of a whole frame** after installation or a power loss is
  the controller's own staggered `on_all` and the nodes' boot policies,
  not a loop of `port_on`.
- **List the controllers in the plan.** Like any PDU on a management
  VLAN, the provider's scan does not find them by itself; it reaches
  them through the router.
- **Pin each controller's certificate** from `GET /id` when it is added
  to the plan ([Overview](overview.md#connecting)).
