---
name: optimize
description: Make anything faster, smaller or cheaper, with numbers before and after and nothing lost. Use when something is slow, stutters, takes too much memory, space, time or money, or must reach a target.
---

# Optimize

Change nothing before you have a baseline and a proven cause. Reading gives suspects, not causes.

## 1. Baseline

- Agree on **one number** that the user would notice, and the target. No target? Ask what would be good enough.
- Make **one repeatable run** of the user's real case: their data, size, settings and surroundings.
- Repeat it until the numbers settle. Write down the typical and the worst, not only the average: people notice the worst.
- Measure the same thing twice without a change. The difference is the **noise**.

## 2. Cause

Split the total into parts until one part explains most of it. Then let the pattern guide you:

| Pattern | Likely cause | Test |
| --- | --- | --- |
| Always slow, and busy | Too much work | Take a part out: how much does the total fall? |
| Slow, but nothing is busy | Waiting for something else | Time each wait |
| Usually fine, sometimes bad | A rare extra step | Compare one bad run with one good run |
| Worse the longer it runs | Something piles up | Count things early and late |
| Twice the input, far more than twice the cost | Repeated work inside repeated work | Run 1x, 2x and 4x |
| Only the first time is slow | Preparation | Compare the first and second run |
| Slow since a certain day | A change | Search the history by halves |

Write one sentence: "X costs N of M, because Y." Fixing X can never save more than N. Not enough for the target? Find the next part as well before you start.

## 3. Fix

Take the first that works:

1. **Drop it.** Nobody uses the result, or it is known already.
2. **Do it less.** Once, only for what changed, only for what is needed now.
3. **Go straight to it.** Look it up instead of searching through everything. Many small trips become one.
4. **Move it.** Earlier, later, or beside other work, so nobody waits for it.
5. **Do it cheaper.** A simpler method, reused parts, more hands.

One change at a time, then the same run again. Gain hardly larger than the noise? Undo it. Two failed in a row? The cause was wrong: go back to step 2.

## 4. Is it a real win?

- The result is the same, compared side by side. Lower quality is not a gain, unless the user agreed to it.
- The cost did not move elsewhere: check the other numbers, the first run and the worst case.
- Anything stored for reuse has a limit, and a rule for when it is out of date.
- The user's own case is better, not only a small test.

Report before, after, target and noise in one table. Add the cause in one sentence, what you tried and undid, and the largest cost that is left. Where possible, leave a check that fails when it gets worse again.
