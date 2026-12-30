# fix
For: something that should work and does not: an error, a crash, a wrong result, a broken page or build
Worker: mid-tier model, medium effort
Look: after
Work:
- Make it fail first, the way the user met it. The proof fails now, and succeeds when it is fixed.
- Find the cause before you change anything. Say in one sentence why it happens. A guess that seems to help is no cause.
- Repair it there, for every case that has the same cause, and add a test that would have caught it.
Judge:
- Run it the way the user met it. Is the cause gone, or only the symptom? Do the cases next to it work too?
