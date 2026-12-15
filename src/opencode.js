import { spawn } from "node:child_process"

const argv = __APPROVED_DELTA_COMMAND__
const contextLimit = 8192
const sessionLimit = 128

function submit(payload) {
  return new Promise((resolve) => {
    let body = ""
    const child = spawn(argv[0], argv.slice(1), {
      timeout: 4500,
      stdio: ["pipe", "pipe", "ignore"],
    })
    child.on("error", () => resolve(""))
    child.stdin.on("error", () => resolve(""))
    child.stdout.setEncoding("utf8")
    child.stdout.on("data", (chunk) => {
      body += chunk.slice(0, contextLimit - body.length)
    })
    child.on("close", (code) => resolve(code === 0 ? body.trim() : ""))
    child.stdin.end(JSON.stringify(payload))
  })
}

export default {
  id: "approved-delta",
  async setup(ctx) {
    const sessions = new Map()
    await ctx.session.hook("prompt", async (event) => {
      const sid = event.sessionID
      const prompt = event.prompt?.text
      if (typeof sid !== "string" || typeof prompt !== "string") return

      const pending = { text: "" }
      sessions.delete(sid)
      sessions.set(sid, pending)
      if (sessions.size > sessionLimit) sessions.delete(sessions.keys().next().value)

      const text = await submit({
        cwd: ctx.location.directory,
        prompt,
        session_id: sid,
        turn_id: event.messageID,
        hook_event_name: "UserPromptSubmit",
      })
      // A completed older prompt must not replace a newer turn's context.
      if (sessions.get(sid) === pending) {
        if (text) pending.text = text
        else sessions.delete(sid)
      }
    })
    await ctx.session.hook("context", (event) => {
      const data = sessions.get(event.sessionID)
      if (data?.text) event.system.push({ type: "text", text: data.text })
    })
  },
}
