# feature
For: new behaviour that people or programs use: a command, an option, an API, a rule of a game, a service
Look: first
Work:
- First write down how it is used: the exact command, call or action, and what comes back. Follow what the project already does for names, output, errors and settings.
- Then the thinnest version that works from end to end, through the real way in. Run it. Only then the rest, and build and test only the part you are in.
- Then what goes wrong: missing, empty, wrong, very large and repeated input. An error says what is wrong and what to do.
- The proof uses it as people do, not only its inner parts. Help and docs that list such things name it too.
Judge:
- Use it yourself, only from its help or docs. Then try to break it: wrong input, nothing, twice, stopped halfway.
- Is it reachable in the real program, or only in a test?
