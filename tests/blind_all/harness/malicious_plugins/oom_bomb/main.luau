-- Malicious plugin: allocates > 24 MiB (> 16 MiB VM limit) on load
local sink = {}
for i = 1, 24 do
    local ch = string.char(65 + (i % 26))
    sink[i] = string.rep(ch, 1024 * 1024) .. ":" .. tostring(i)
end

return {
    render = function()
        return tostring(#sink)
    end,
}
