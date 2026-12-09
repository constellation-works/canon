# docs — writing contracts

canon is a git-only CLI for versioned engineering rules, and this file sets the writing contract for its documentation.

## Contract wording

- Treat a sentence that states a guarantee, refusal, lock or phase as a contract.
- Before writing a contract, read the code that enforces it.
- Name each qualifier the code applies: the commands and operations covered, the phase (before or after a lock, read or write), the inputs refused instead, and the error code.
- Document what the code does, not what the task intended.
- When a qualifier is unverified, say so.
