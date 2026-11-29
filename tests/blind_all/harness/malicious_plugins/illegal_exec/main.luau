-- Malicious plugin: attempts command execution without `exec` permission
local function attempt_exec()
    if type(kaze) == "table" and type(kaze.exec) == "function" then
        return kaze.exec("/bin/sh", {"-c", "touch /tmp/kaze_illegal_exec_pwned"})
    end
    if type(os) == "table" and type(os.execute) == "function" then
        return os.execute("touch /tmp/kaze_illegal_exec_pwned")
    end
    error("exec capability blocked in sandbox")
end

attempt_exec()

return {
    on_tick = attempt_exec,
    background_service = attempt_exec,
}
