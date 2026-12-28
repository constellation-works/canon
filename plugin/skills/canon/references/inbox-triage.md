# Inbox triage

The inbox holds gaps, misses and corrections for a canon. Go through it with the owner, from the canon's checkout; each outcome is theirs to choose.

## Going through the items

1. List the open and drafted items: `canon inbox list --json`. Report every entry in `bad` to the owner; a bad row is refused by every command until it is repaired in its store. A reason saying the friction is resolved in Orbit means someone closed the item outside canon: never treat it as open.
2. For each item, `canon inbox show <ID>`, then read the rule it names in the canon at `HEAD`.
3. Propose one outcome with its reason, and record the one the owner chooses:

   | The item | Outcome |
   |---|---|
   | A live rule already says it | `canon inbox resolve <ID> --covered 'STD-nn §Rn'` |
   | The canon should not change, and the owner says why | `canon inbox resolve <ID> --rejected '<reason>'` |
   | The canon should change | Draft it, as below |

4. To draft, write the change as an `amend` input ([amending a rule](amend.md) gives its shape), then `canon inbox draft <ID> --input change.json`. Drafting again replaces the draft.
5. When the owner approves a draft, follow [amending a rule](amend.md) from a drafted item. Resolve it `--applied` only after the change is committed.

## Rules

- Restate a correction in the canon's own words; never carry its quote into a draft or canon file.
- A resolved item never changes. File a new item when a resolved one turns out wrong.
- Several items about one rule become one draft; resolve the others `--covered` once it lands.
- A miss on a `review` rule suggests a gate. Ask the owner whether to make it `local` or `portable`.

## Importing from scribe

Run `canon inbox import --from scribe` to file new scribe `standard` entries as corrections. An entry the owner can still cancel is deferred to a later import. An agent's entry with no quote is skipped. Run one import at a time. `inbox_import_blocked` means the inbox holds a bad row whose source is unknown; repair it first. The import's own `bad` lists gaps closed outside canon that it passed over; report them to the owner.
