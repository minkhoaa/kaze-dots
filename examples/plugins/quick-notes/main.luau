local notes = {}

local function load_notes()
    local saved = kaze.state.get("items")
    if type(saved) == "table" then
        notes = saved
    end
end

local function save_notes()
    kaze.state.set("items", notes)
end

load_notes()

function query(text)
    local q = string.gsub(text or "", "^%s*(.-)%s*$", "%1")
    local results = {}
    if q ~= "" then
        table.insert(results, {
            id = "add:" .. q,
            title = "Add note: " .. q,
            subtitle = "Save to quick notes",
            glyph = "plus",
            score = 1000,
        })
    end
    local lower_q = string.lower(q)
    for i, item in ipairs(notes) do
        if lower_q == "" or string.find(string.lower(item), lower_q, 1, true) then
            table.insert(results, {
                id = "copy:" .. tostring(i),
                title = item,
                subtitle = "Press Enter to copy note",
                glyph = "file-text",
                score = 900 - i,
            })
        end
    end
    return results
end

function activate(id)
    if string.sub(id, 1, 4) == "add:" then
        local body = string.sub(id, 5)
        if body ~= "" then
            table.insert(notes, 1, body)
            save_notes()
        end
    elseif string.sub(id, 1, 5) == "copy:" then
        local idx = tonumber(string.sub(id, 6))
        if idx and notes[idx] then
            kaze.clipboard.copy(notes[idx])
        end
    end
end
