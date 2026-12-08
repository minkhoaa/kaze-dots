local count_label = "--"
local checking = false

function render()
    return {
        text = checking and "..." or count_label,
        icon = "package",
        tooltip = "Click to check pending Arch updates",
    }
end

function on_click()
    if checking then
        return
    end
    checking = true
    kaze.exec({ "checkupdates" }, function(ok, stdout)
        checking = false
        if not ok then
            count_label = "0"
            return
        end
        local lines = 0
        for _ in string.gmatch(stdout or "", "[^\r\n]+") do
            lines = lines + 1
        end
        count_label = tostring(lines)
    end)
end
