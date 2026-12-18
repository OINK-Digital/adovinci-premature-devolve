# Your first editing brief

AdoVinci prepares a message for an editing agent. You write what you want in the editor, then paste the message into a separate chat to start work.

Use Codex or another agent that can run local commands and access your AdoVinci executable, project folder and media. For feedback on picture and sound, the agent also needs tools that can play both. A chat with no access to your computer can discuss the brief but cannot open the timeline.

## 1. Open your project

Click **Open project** and choose your `.ado` file. If you're starting from scratch, click **Create project**, choose where to save it and add footage with **+ Files** or **Import folder**. For the example below, use a project with clips on the timeline.

![The AdoVinci welcome screen with Create project and Open project](images/open-project.png)

## 2. Click Codex in the top right

Look between **Voiceover** and **Project**. The button appears once a project is open. If you want feedback on one section, move the playhead there or select the clips first.

![The pointer on Codex between Voiceover and Project](images/codex-button.png)

## 3. Type your request in the large dark box

Check the project name under **EDITING BRIEF**. Click where it says **Describe the story, length, pacing, and anything to keep or change…** and write in plain language.

![The prompt box above Review only, Preview copied text and Copy Codex brief](images/editing-brief.png)

For a first try, tick **Review only** and enter this prompt.

> Watch and listen to the first minute. Where does the story really start? Give me two suggested cuts with timecodes and explain what each would improve. Leave the project unchanged.

**Review only** starts unchecked. Ticking it tells the agent to leave the timeline and notes alone. It can still make local preview clips. The checkbox is an instruction to the agent, so keep a backup if you need to protect the original.

## 4. Preview and copy the brief

Click **Preview copied text** to see what the agent will receive. AdoVinci adds the paths to the editor and project, the current revision, playhead, track, selection and instructions for using the editor. These details help the agent find the right project and understand what you meant by “this section”.

Click **Copy Codex brief**. If it's greyed out, enter some text and wait for any pending save to finish. Look for **Brief copied. Paste it into Codex to begin.**

Copying puts text on your clipboard. It sends nothing and starts no editing. Your footage is separate. After you submit the message, your agent may process previews or audio remotely. Check the paths and your agent's privacy settings before sending.

## 5. Paste the whole message into your agent chat

Switch to your agent, open a chat with access to the project folder, click the message box, press **Ctrl+V** on Windows and send. Keep the extra instructions beneath your prompt. You don't need to paste anything back into AdoVinci.

The brief works without installing a skill. If your agent needs more guidance, ask it to read [SKILL.md](../skills/adovinci-video-editing/SKILL.md) in the extracted folder. The skill points to the [editing guide](EDITORIAL.md) and [API reference](API.md).

## 6. Review the answer or save an edit

For a review, read the suggestions in chat and play those timecodes in AdoVinci. If you want an edit, return to **Codex**, untick **Review only** and specify what the agent may save. For example, “Remove the repeated opening sentence, keep the second take and leave the music alone. Save this as one undo step.” Copy and send the fresh brief.

The agent can save directly into the project. Avoid editing the same section while it works. When it finishes, play the result in AdoVinci. To reverse the latest batch, focus the timeline and press **Ctrl+Z** on Windows. If you changed projects or revised the timeline, copy a new brief before continuing.
