# Companion Guardian CLI

One Companion guardian per execution account keeps explicitly launched SSH
or WSL tasks alive across desktop close. A new terminal starts normally.
Use `warpai list`, `warpai resume task1` and `warpai stop task1` to manage the
existing process. Start a guarded task with `warpai run program args --name task1`.

- [Requirements](PRD.md) and [technical design](../2.1.0/GUARDIAN.md)
- [CLI contract](CLI.md) and [private API](API.md)
- [Implementation tasks](TASKS.md) and [verification](VERIFY.md)
- [Implementation results](IMPLEMENTATION.md) and [release plan](../2.1.0/GUARDIAN-RELEASE.md)
