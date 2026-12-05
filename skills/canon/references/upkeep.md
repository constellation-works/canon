# The upkeep pass

A pass removes what the canon no longer uses. `canon upkeep` only lists candidates; the owner decides each one in the session.

1. Run `canon status --clones <the directory holding each adopter's clone>` from the canon's checkout, and check that it says a pass is due, unless the owner asked for one.
2. Run `canon upkeep --clones <the same directory> --json`. Without `--clones` the adopters are absent, and the kinds that read them are `not computed`.
3. Tell the owner every kind that is `not computed` and what it lacks, before any candidate.
4. Go through each candidate with the owner and propose one outcome:

   | Candidate | Propose |
   |---|---|
   | `unused`: a `review` rule with no signal since the last pass | Retire it, or give it a gate |
   | `unproven`: a `seeded` or `unrecorded` rule with no signal ever | Retire it, or record its origin |
   | `contested`: deviations in two or more adopters, or two or more open gaps | Change it |
   | `overlapping`: two rules sharing their wording or cited together | Merge them, when they state one principle |
   | `missed`: a `review` rule with misses | Give it a gate |

5. Write each retire, merge or change with `canon amend` ([amending a rule](amend.md)).
6. For a candidate the owner keeps, run `canon upkeep keep 'STD-nn §Rn' --reason '<their reason, one line>'`. Later passes skip it until a newer signal names it.
7. Run `canon upkeep close` to append the pass's line to `UPKEEP.md`, show the owner the diff, and commit it with the pass's amends. That commit marks the pass.

- An overlap is lexical. Whether two rules are one principle is the owner's judgement.
- `shallow_clone`: the pass needs the canon's full history; fetch it unshallowed.
- `upkeep_uncommitted`: `UPKEEP.md` has another uncommitted change; commit or drop it first.
