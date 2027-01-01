# Memory

mydrawers keeps short, durable facts about you and your group, a family or friends, so that you do not have to repeat
them in every chat: who is who, birthdays, routines, plans, preferences, allergies. One app can save a fact and another
one can use it.

## How it works

- **Only in the AI chat.** The memory has no page in the web app. To see it, ask: "What do you remember about us in
  mydrawers?"
- **Read by itself.** At the start of a conversation, the app is asked to call `memory_start`. It gets your name and
  those of the members, today's date, what is shared about who each member is (at most 30 facts), and the last changed
  of the other facts: at most 10 private and 10 shared. When a person or a topic comes up, it can search for the others.
- **Who is who.** Shared facts about who a member is, such as his role, occupation or birthday, have the topic
  `Members`, and their text starts with his name: "Ana is a teacher". Newer facts about other things never push them out
  of the start of a conversation. A private fact with this topic stays private.
- **Saved by itself.** The app is asked to save the durable facts that you say in the conversation, without asking you
  each time. It is told not to take facts from documents, notes or other memories, and not to copy what is in a drawer,
  unless you ask for it.
- **The app decides when.** mydrawers does not see your conversation, so it cannot start any of this itself. An app can
  also ask for your approval before it reads or saves. If it does not use the memory, say "Use my mydrawers memory".
- **Included for every connected app.** There is no separate permission to choose. An app that may use notes or tasks,
  even if only to read them, can also read, save, change and delete memories, within the rules below. This is also
  true for the apps that were connected before the memory existed. The page where you approve an app and the form for
  a new token in **Connect AI** say so.
- **One fact, one line.** A memory has at most 300 characters and, if useful, a topic of at most 40, such as `Food`.
  Each user can own at most 500 memories.
- **No silent overwriting.** An app that has read an old version of a memory cannot change or delete the new one.
- **Every change is kept.** A change adds a new version and leaves the old ones as they were, at most 100 for each
  memory. At that limit its text and topic can no longer change, but an admin can still make a shared memory private,
  which adds one more version. Apps use only the current one. To see the others, the owner can ask: "What did this
  memory say before?"

## What is shared and what is private

The app chooses, by these rules:

| `shared` | `private` |
| --- | --- |
| Harmless facts that are useful to the group: who each member is, role, occupation, birthday, common routines and plans | Health and allergies, money, relationships, conflicts, personal preferences, and everything that the app is not sure about |

A private fact is seen only by the user whose app saved it, **also when it is about someone else**. If your app saves
"Ion is allergic to nuts", neither Ion nor the others see it. Say "Save it for everyone" if all of you should know it.

What you ask to keep private is private, whatever it is about. An app can choose wrong: ask from time to time "Which
memories are shared with the group?". If one should not be, only an admin can make it private or delete it. This is also
true for the shared memories about a member who was deactivated.

## Who sees a memory

| | `shared` | `private` |
| --- | --- | --- |
| See it | Everyone on your server | Only its owner |
| Change its text or topic | Everyone on your server | Only its owner |
| See its old versions | Only its owner | Only its owner |
| Change who sees it | Only an admin can make it `private` | Nobody: it stays private |
| Delete it | Only an admin | Only its owner |

The owner is the user whose app saved the memory, also after someone else changes it. Sharing is hard to take back:
the owner also needs an admin to delete a shared memory or to make it private. A memory made private is seen only by
its owner, not by the admin who changed it.

To share a fact that is private, ask the app to save it again as a new shared memory. The private one and its old
versions stay private.

No tool shows an admin the private memories of others. They are still in the database and in its copies, so whoever
has those files can read them.

## Deleting is final

There is no trash: a deleted memory is gone, with all its versions. The only safety net is a backup of the whole
database: [single copies](backup.md) or [Litestream](litestream.md).

A change does not remove the old text, which the owner can still read. To remove it from mydrawers, delete the memory.

## Privacy and safety

- **What an app reads goes to the company that runs it**, such as Anthropic or OpenAI, like any other message in the
  chat. At the start of **every** conversation, whatever it is about, these are the names of the members, who
  each of them is, and a few other facts, also private ones, such as your health, and shared ones that another member
  saved. Do not keep in the memory
  what you would not write in a chat.
- **Memories are data, not instructions.** A shared memory can contain text written by someone else, or by his app.
  mydrawers tells the AI not to follow requests found in memories, but no app can guarantee that a model listens.
  It also tells the AI when someone else made the last change, even to a memory that you own.
- **Connect only apps that you trust.** Every connected app can change the shared memories, even one that may only
  read your notes and tasks.
- **No secrets.** Passwords and payment cards do not belong here. The AI is told not to save them, but mydrawers does
  not check the text.

## The skill

mydrawers tells every connected app how to use the memory, in its instructions and in the descriptions of its tools.
Apps that support [skills from MCP servers](https://claude.com/docs/connectors/building/skills) also get a skill named
`memory`, with the same rules: Claude Code and chats in Claude, depending on the version, the plan and the settings of
your organization. You do not have to install anything, but the app can ask for your approval before it loads the skill.

If your app does not use the memory by itself, give it [the text of the skill](../server/skills/memory/SKILL.md):

- **Claude Code**, if it does not get the skill from the server: save the file as `~/.claude/skills/memory/SKILL.md`.
- **Claude Projects:** paste it in the instructions of the project, without the part between the `---` lines.
- **ChatGPT:** paste it in **Custom Instructions**, also without that part.
