-- Malicious plugin: repeatedly throws runtime errors to trigger 3-strike Faulted isolation
local function boom()
    error("crash_3x intentional plugin failure")
end

boom()

return {
    render = boom,
    on_tick = boom,
    bar_widget = boom,
    background_service = boom,
}
