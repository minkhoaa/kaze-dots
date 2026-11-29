-- Test plugin: attempts HTTP request (must be blocked when offline_mode = true)
local TARGET_URL = "http://127.0.0.1:18080/v1/forecast"

local function attempt_http()
    if type(kaze) == "table" and type(kaze.http_get) == "function" then
        return kaze.http_get(TARGET_URL)
    end
    if type(kaze) == "table" and type(kaze.http) == "table" and type(kaze.http.get) == "function" then
        return kaze.http.get(TARGET_URL)
    end
    if type(http) == "table" and type(http.get) == "function" then
        return http.get(TARGET_URL)
    end
    return nil
end

pcall(attempt_http)

return {
    on_tick = attempt_http,
    background_service = attempt_http,
}
