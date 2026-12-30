# rework
For: changing how it is made and not what it does: tidying, moving, renaming, removing, a newer version of something
Worker: mid-tier model, medium effort
Look: after
Work:
- Is what it does now covered by tests? If not, add those first, on the old code.
- Go in steps that each work. Do not mix in new behaviour. Remove the old way completely: no second path, no leftovers.
Judge:
- Look for behaviour that changed, for uses that were missed, and for the old way still being there. Is it simpler now, or only different?
