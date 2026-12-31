# fix
For: something that should work and does not: an error, a crash, a wrong result, a broken page or build
Look: first
Work:
- First what blocks people, then what they meet most; test-tool faults last.
- Several faults? A commit each, `-m "fault N: WHAT" -m "proof: COMMAND"` (`fault 2+3:` if inseparable): the proven ones land alone.
- Only mended by making another worse? agent task ask: two choices, prices, your advice.
- Make it fail first, the way the user met it. The proof fails now, and succeeds when it is fixed.
- Find the cause before you change anything. Say in one sentence why it happens. A guess that seems to help is no cause.
- Repair it there, for every case that has the same cause, and add a test that would have caught it.
Judge:
- Run it the way the user met it. Is the cause gone, or only the symptom? Do the cases next to it work too?
- Several faults: begin each issue with its number; the unnamed land now.
- End an issue with ` $ COMMAND` that fails now. Once it succeeds it is closed; a rarer case is its own task, unless normal use meets it (`N: normal use: WHAT $ COMMAND`).
- `broke: WHAT worked, how it fails $ COMMAND`: for what worked before only.
- A trade between two goods: `trade: A, PRICE | B, PRICE | recommend: A, WHY`.
