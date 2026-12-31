# rework
For: one small, named place: change how it is made and not what it does (tidy, split, replace, a newer version). "Refactor" with no one small place named is `refactor`
Look: first
Work:
- Is what it does now covered by tests? If not, add those first, on the old code.
- List every place that has to change with one search, then change them all, and only then build and test, just the parts you touched.
- Go in steps that each work. Do not mix in new behaviour. Remove the old way completely: no second path, no leftovers.
Judge:
- Look for behaviour that changed, for uses that were missed, and for the old way still being there. Is it simpler now, or only different?
