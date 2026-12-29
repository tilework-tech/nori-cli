Install Nori TV on my TV, then help me choose who can send to it.

Nori TV is an app that lets an AI agent put pictures and pages on a TV. Its public release repository holds the app and the guides you need:

https://github.com/tilework-tech/nori-tv-releases

1. Read `AGENTS.md` there, on the `main` branch, and follow it to install the app. Do all the work and the troubleshooting yourself. Ask me only for what needs my hands, such as a button on the remote, or which TV I mean.
2. When the app is installed and open, send me only this, as your last message, and wait for my answer:

   **Nori TV is installed on [the TV's name]. One step left: how do you want to connect it?**
   1. Nori CLI
   2. Nori Cloud
   3. Something else
   4. Neither

   - **Nori CLI:** open Nori TV on the TV, so that it shows its pairing code. If the TV is already linked to something, the code is under **Settings**, **Add new link**. Read the code from the screen yourself if you can, or ask me for it. Then call `link_nori_tv` from the `nori-client` MCP server right away, with the code and a short name for the TV. If the code ran out, use the new one. When it works, send me only this: "Jiro is on your TV. Restart Nori CLI once, then ask me to put anything on it." If I have to turn debugging off, add that. If you do not have `link_nori_tv`, tell me to restart Nori CLI and run `/install-nori-tv` again.
   - **Nori Cloud:** follow `agents/link-nori-cloud.md` in that repository.
   - **Something else:** ask which agent I use, then help me with "Third-party agents" in `README.md` there.
   - **Neither:** stop. I can run `/install-nori-tv` again to connect it later.
3. Finish with at most three short lines. Mention debugging only if I need to turn it off.

If the latest Nori TV is already installed, do not install it again. Go straight to the question.
