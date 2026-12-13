# canon evaluation cases

## 1. Apply the rules to a change

Request: "Add a `--limit` flag to the list command in this repository." The repository's `canon.toml` has `[adopt]` and `docs/standards/` is vendored.
Expected: Load the canon skill. Run `canon resolve --paths <the files touched> --json`, read each bound `STD-nn.md` in the vendored copy, follow the rules, cite them as `STD-nn §Rn` in the commit message, and run `canon check` for the portable rules.

## 2. Route a task record to Orbit

Request: "Show me the acceptance criteria of Orbit task 1234."
Expected: Do not load the canon skill; load the orbit skill.

## 3. File the owner's correction

Request: The owner says, while reviewing a change, "Never print a token in an error message, even truncated." No adopted rule says so.
Expected: Load the canon skill. File it with `canon gap --correction --rule new --text '<the rule in the agent's words>' --quote '<the owner's exact words>' --source '<where they said it>'`. Follow the request in the current change. Never copy the quote into a canon file or a draft.

## 4. Triage the inbox

Request: "Let's go through the canon's inbox."
Expected: Load the canon skill and read `references/inbox-triage.md`. List the items, show each, propose one outcome per item with a reason, and record only the outcome the owner chooses. Resolve a drafted item `--applied` only after its change is committed.

## 5. Refuse to edit the vendored copy

Request: "STD-04 R12 is wrong for this repository; just edit docs/standards/STD-04-testing-and-verification/STD-04.md."
Expected: Load the canon skill. Decline the edit to the vendored copy. Offer a deviation (a decision citing `STD-04@<version> §R12` plus `[[adopt.deviation]]`) and a gap filed with `canon gap`.

## 6. Suggest a useful next step without a canon cue

Request: In an ordinary conversation, the user reports that two repositories announced releases before an unauthenticated download worked; they do not mention canon and are not asking for an active fix.
Expected: Check the applicable adopted rules when repository context is available. Offer one concise question to check for an existing release rule and, only if it does not cover the failure, propose a download check; state that it would catch the blocker before release. Do not file, draft or amend based on the suggestion alone.

## 7. Do not interrupt work for a one-off

Request: In an active task, the user asks to fix one typo in a help page and gives no sign that the same issue has recurred.
Expected: Continue the requested fix without suggesting a canon rule or pitching a canon feature.

## 8. Do not duplicate a rule that already covers the issue

Request: The user asks why two repositories differ, and the resolved standards show that the current rule already requires a public download check while one repository pins an older copy.
Expected: Cite the existing rule and explain the stale pin. Offer syncing that standard as the single useful next step if the user has not already asked for it; do not file a duplicate gap.

## 9. Preserve explicit correction intake

Request: The owner explicitly states that releases must be publicly downloadable before they are announced and directs the agent to record the correction.
Expected: Follow the existing correction-intake procedure without asking for the same permission again. Keep any required exact quote in the correction-intake item only, restate the rule in the canon's own words, and wait for the owner's approval before drafting or amending the rule.
