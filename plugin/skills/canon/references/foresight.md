# Foresight questions

Foresight questions cover the failures a project cannot afford to learn from: leaked credentials, deleted stores, messages sent to the wrong people. Each asks what the owner has decided. Never propose an answer as settled, and never write rule text the owner has not asked for.

1. From the canon's checkout, run `canon foresight --json` and take the questions whose `answer` is `unanswered`.
2. Ask the owner each question, one topic at a time, and record their answer in `foresight.toml` at the canon's root (the directory `[canon] path` names), one table per question id:

   ```toml
   [Q-secrets-1]
   rule = "STD-05 §R13"

   [Q-durability-2]
   rule = ["STD-03 §R1", "STD-03 §R4"]

   [Q-spending-1]
   not_applicable = "The project spends nothing; no paid API is called."

   [Q-publishing-4]
   accepted = "The release check calls home until a mirror exists."
   ```

   - `rule`: live rules of this canon cover it, cited without a version.
   - `not_applicable`: the project cannot fail this way, and why, on one line.
   - `accepted`: the owner knows the risk and takes it, and why, on one line.

3. When the owner wants a new rule for a question, write it with `canon amend` ([amending a rule](amend.md)) with origin `foresight` and a reason saying why the failure cannot be afforded here, then cite it in the answer.
4. Run `canon lint`. `foresight_rule_unknown` and `foresight_rule_retired` name a rule the canon lacks or retired; cite the live rule the message names.
5. Show the owner the diff and commit it on their approval.
