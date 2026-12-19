# Contextual discovery

Use this guide when ordinary engineering work reveals a recurring problem that an existing canon workflow can address, even if the user does not name canon.

## Check the existing rule

- Before suggesting a new or changed rule, follow [Applying the standards to a change](../SKILL.md#applying-the-standards-to-a-change) and read the rule pinned by the affected repository.
- If repository or path context is missing, ask only for what is needed to identify the applicable rule; do not claim that a rule is absent.
- If an existing rule already covers the behavior, cite it and focus on adherence, a stale pin or a documented local deviation; do not suggest a duplicate rule.
- Distinguish a reusable engineering principle from a one-repository convention; keep a local convention local unless evidence shows it applies across adopters.

## Offer one next step

- Name the observed problem, offer one concrete next action in the user's terms, and state the benefit or risk it addresses.
- Ask a short question when the next action is only a suggestion; do not file an item, draft or amend based on that suggestion alone.
- Skip the suggestion when it would interrupt active work, repeats an action already asked for, answered or declined, or rests on a one-off or low-signal observation.
- When the user explicitly requests an action, follow its normal procedure and approval gates without asking for the same permission again.
- For an explicit owner correction, follow [Rules on every use](../SKILL.md#rules-on-every-use); do not let discovery change correction intake or the owner's approval of a rule change.
- Never pitch an unimplemented canon feature or imply that an observation proves a rule is missing.

## Match the signal to a workflow

| Signal in the conversation | Best-fitting next step |
| --- | --- |
| The same review finding or agent correction keeps recurring | Check the applicable rule first; offer to file a gap only when the rule is missing, ambiguous or impractical, or to consider an enforceable check when a review-only rule keeps being missed. |
| Repositories apply different versions of the same requirement, or a pinned copy is stale | Compare the adopted rules and pins; offer to adopt or sync an existing standard before proposing a duplicate rule. |
| A rule's meaning is unclear for one change, or it does not fit one repository | Offer to clarify the rule's application with the owner or document a local deviation; do not broaden a local exception into a canon-wide rule without evidence. |
| A team repeatedly performs the same manual verification | Check whether the rule already states the requirement, then offer a check only when the behavior can be verified mechanically and the rule belongs in that standard. |
| An owner is unsure which standards a repository has adopted or whether its pins have drifted | Offer to inspect the affected adopters with `canon status`. |
| An owner asks whether the canon is governing well | Offer `canon health` to inspect rule counts, checks and inbox readings. |
| An owner wants to see check findings or unfinished reader coverage | Offer `canon check --by-rule` for findings when the vendored checks are trusted, or `canon due` for files still owed; record `canon certify` only after the reader confirms the review. |
| An owner asks whether rules still help or overlap | Offer an upkeep pass to review candidates; let the owner choose what to keep, merge or retire. |
| An owner faces an unanswered risk question | Offer to ask the owner that focused foresight question; do not answer it on their behalf. |
| A new repository needs shared engineering rules | Check for an existing suitable standard and offer adoption; reserve a new canon for an owner who wants to maintain a separate rule set. |

Use one example of the signal and one suggested action, not a menu of canon commands.

When two repositories announced releases while public downloads still failed, offer:

```text
Would you like me to check the adopted release rules and, if they do not already cover this failure, propose a check that verifies an unauthenticated download before an announcement? That would catch the blocker before release.
```

- During an active task to fix a one-off typo, make the requested edit and skip a canon suggestion; there is no recurring rule problem, and the extra prompt would interrupt the work.

- If the adopted standard already requires the download check, point to that rule and help address compliance or pin drift; do not propose adding the same rule again.
