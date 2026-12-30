# fix
For: something that should work and does not: an error, a crash, a wrong result, a broken page or build
Look: first
Work:
- Make it fail first, the way the user met it. The proof fails now, and succeeds when it is fixed. Does one run show several faults? Then all of them are this task: write the list, repair every one, each tried alone, and run the whole once at the end.
- Find the cause before you change anything. Say in one sentence why it happens. A guess that seems to help is no cause.
- Repair it there, for every case that has the same cause, and add a test that would have caught it.
Judge:
- Run it the way the user met it. Is the cause gone, or only the symptom? Do the cases next to it work too?
