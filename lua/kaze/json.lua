local M = {}

local function utf8_from_codepoint(cp)
    if cp <= 0x7F then
        return string.char(cp)
    elseif cp <= 0x7FF then
        return string.char(
            0xC0 + math.floor(cp / 0x40),
            0x80 + (cp % 0x40)
        )
    elseif cp <= 0xFFFF then
        return string.char(
            0xE0 + math.floor(cp / 0x1000),
            0x80 + (math.floor(cp / 0x40) % 0x40),
            0x80 + (cp % 0x40)
        )
    elseif cp <= 0x10FFFF then
        return string.char(
            0xF0 + math.floor(cp / 0x40000),
            0x80 + (math.floor(cp / 0x1000) % 0x40),
            0x80 + (math.floor(cp / 0x40) % 0x40),
            0x80 + (cp % 0x40)
        )
    end
    error("unicode codepoint out of range: " .. tostring(cp), 0)
end

local ESCAPES = {
    ['"'] = '"',
    ["\\"] = "\\",
    ["/"] = "/",
    ["b"] = "\b",
    ["f"] = "\f",
    ["n"] = "\n",
    ["r"] = "\r",
    ["t"] = "\t",
}

function M.decode(src)
    assert(type(src) == "string", "json.decode expects a string")
    local pos = 1
    local len = #src
    local depth = 0
    local MAX_DEPTH = 512
    local parse_val

    local function skip_ws()
        while pos <= len do
            local b = src:byte(pos)
            if b == 32 or b == 9 or b == 10 or b == 13 then
                pos = pos + 1
            else
                break
            end
        end
    end

    local function parse_str()
        pos = pos + 1
        local out = {}
        while pos <= len do
            local b = src:byte(pos)
            if b == 34 then
                pos = pos + 1
                return table.concat(out)
            elseif b == 92 then
                pos = pos + 1
                local e = src:sub(pos, pos)
                if e == "u" then
                    local hex4 = src:sub(pos + 1, pos + 4)
                    local cp = hex4:match("^[0-9a-fA-F][0-9a-fA-F][0-9a-fA-F][0-9a-fA-F]$") and tonumber(hex4, 16) or nil
                    if not cp then
                        error("invalid unicode escape in JSON at " .. pos, 0)
                    end
                    pos = pos + 5
                    if cp >= 0xD800 and cp <= 0xDBFF then
                        if src:sub(pos, pos + 1) ~= "\\u" then
                            error("unpaired high surrogate in JSON string at " .. pos, 0)
                        end
                        local low_hex = src:sub(pos + 2, pos + 5)
                        local low_cp = low_hex:match("^[0-9a-fA-F][0-9a-fA-F][0-9a-fA-F][0-9a-fA-F]$") and tonumber(low_hex, 16) or nil
                        if not low_cp or low_cp < 0xDC00 or low_cp > 0xDFFF then
                            error("invalid low surrogate in JSON string at " .. pos, 0)
                        end
                        cp = 0x10000 + (cp - 0xD800) * 0x400 + (low_cp - 0xDC00)
                        pos = pos + 6
                    elseif cp >= 0xDC00 and cp <= 0xDFFF then
                        error("unpaired low surrogate in JSON string at " .. pos, 0)
                    end
                    out[#out + 1] = utf8_from_codepoint(cp)
                elseif ESCAPES[e] then
                    out[#out + 1] = ESCAPES[e]
                    pos = pos + 1
                else
                    error("invalid escape in JSON string at " .. pos, 0)
                end
            elseif b < 32 then
                error("unescaped control character in JSON string at " .. pos, 0)
            else
                out[#out + 1] = src:sub(pos, pos)
                pos = pos + 1
            end
        end
        error("unterminated JSON string", 0)
    end

    local function parse_num()
        local p = pos
        if src:byte(p) == 45 then
            p = p + 1
        end
        local d = src:byte(p)
        if not d or d < 48 or d > 57 then
            error("invalid JSON number at " .. pos, 0)
        end
        if d == 48 then
            p = p + 1
            local nxt = src:byte(p)
            if nxt and nxt >= 48 and nxt <= 57 then
                error("invalid JSON number at " .. pos, 0)
            end
        else
            p = p + 1
            while p <= len do
                local b = src:byte(p)
                if b >= 48 and b <= 57 then
                    p = p + 1
                else
                    break
                end
            end
        end
        if src:byte(p) == 46 then
            p = p + 1
            local fd = src:byte(p)
            if not fd or fd < 48 or fd > 57 then
                error("invalid JSON number at " .. pos, 0)
            end
            p = p + 1
            while p <= len do
                local b = src:byte(p)
                if b >= 48 and b <= 57 then
                    p = p + 1
                else
                    break
                end
            end
        end
        local eb = src:byte(p)
        if eb == 101 or eb == 69 then
            p = p + 1
            local sb = src:byte(p)
            if sb == 43 or sb == 45 then
                p = p + 1
            end
            local ed = src:byte(p)
            if not ed or ed < 48 or ed > 57 then
                error("invalid JSON number at " .. pos, 0)
            end
            p = p + 1
            while p <= len do
                local b = src:byte(p)
                if b >= 48 and b <= 57 then
                    p = p + 1
                else
                    break
                end
            end
        end
        local s = src:sub(pos, p - 1)
        local n = tonumber(s)
        if not n or n ~= n or n == math.huge or n == -math.huge then
            error("invalid JSON number at " .. pos, 0)
        end
        pos = p
        return n
    end

    local function parse_arr()
        depth = depth + 1
        if depth > MAX_DEPTH then
            error("JSON nesting depth exceeded", 0)
        end
        pos = pos + 1
        local arr = {}
        skip_ws()
        if src:sub(pos, pos) == "]" then
            pos = pos + 1
            depth = depth - 1
            return arr
        end
        while true do
            arr[#arr + 1] = parse_val()
            skip_ws()
            local c = src:sub(pos, pos)
            if c == "," then
                pos = pos + 1
            elseif c == "]" then
                pos = pos + 1
                depth = depth - 1
                return arr
            else
                error("expected ',' or ']' in JSON array at " .. pos, 0)
            end
        end
    end

    local function parse_obj()
        depth = depth + 1
        if depth > MAX_DEPTH then
            error("JSON nesting depth exceeded", 0)
        end
        pos = pos + 1
        local obj = {}
        skip_ws()
        if src:sub(pos, pos) == "}" then
            pos = pos + 1
            depth = depth - 1
            return obj
        end
        while true do
            skip_ws()
            if src:sub(pos, pos) ~= '"' then
                error("expected JSON string key at " .. pos, 0)
            end
            local k = parse_str()
            skip_ws()
            if src:sub(pos, pos) ~= ":" then
                error("expected ':' after JSON key at " .. pos, 0)
            end
            pos = pos + 1
            obj[k] = parse_val()
            skip_ws()
            local c = src:sub(pos, pos)
            if c == "," then
                pos = pos + 1
            elseif c == "}" then
                pos = pos + 1
                depth = depth - 1
                return obj
            else
                error("expected ',' or '}' in JSON object at " .. pos, 0)
            end
        end
    end

    parse_val = function()
        skip_ws()
        local c = src:sub(pos, pos)
        if c == "{" then
            return parse_obj()
        elseif c == "[" then
            return parse_arr()
        elseif c == '"' then
            return parse_str()
        elseif c == "t" and src:sub(pos, pos + 3) == "true" then
            pos = pos + 4
            return true
        elseif c == "f" and src:sub(pos, pos + 4) == "false" then
            pos = pos + 5
            return false
        elseif c == "n" and src:sub(pos, pos + 3) == "null" then
            pos = pos + 4
            return nil
        elseif c == "-" or (c >= "0" and c <= "9") then
            return parse_num()
        end
        error("unexpected JSON token at " .. pos, 0)
    end

    local res = parse_val()
    skip_ws()
    if pos <= len then
        error("trailing characters after JSON at " .. pos, 0)
    end
    return res
end

local function escape_str(s)
    local out = s:gsub('[\\"\b\f\n\r\t\0-\31]', function(c)
        local b = c:byte(1)
        if c == '"' then return '\\"'
        elseif c == "\\" then return "\\\\"
        elseif c == "\b" then return "\\b"
        elseif c == "\f" then return "\\f"
        elseif c == "\n" then return "\\n"
        elseif c == "\r" then return "\\r"
        elseif c == "\t" then return "\\t"
        else return string.format("\\u%04x", b)
        end
    end)
    return '"' .. out .. '"'
end

local function is_array(tbl)
    local count = 0
    local max_i = 0
    for k in pairs(tbl) do
        if type(k) ~= "number" or k < 1 or math.floor(k) ~= k then
            return false, 0
        end
        count = count + 1
        if k > max_i then max_i = k end
    end
    return count > 0 and count == max_i, count
end

local function encode_val(v, indent, level, seen)
    local t = type(v)
    if v == nil then
        return "null"
    elseif t == "boolean" then
        return v and "true" or "false"
    elseif t == "number" then
        if v ~= v or v == math.huge or v == -math.huge then
            error("json.encode cannot serialize non-finite number", 0)
        end
        return tostring(v)
    elseif t == "string" then
        return escape_str(v)
    elseif t == "table" then
        if seen[v] then
            error("json.encode cannot serialize cyclic table", 0)
        end
        seen[v] = true
        local arr, n = is_array(v)
        if arr then
            local parts = {}
            for i = 1, n do
                parts[i] = encode_val(v[i], indent, level + 1, seen)
            end
            seen[v] = nil
            return "[" .. table.concat(parts, ",") .. "]"
        end
        local keys = {}
        for k in pairs(v) do
            if type(k) ~= "string" then
                seen[v] = nil
                error("json.encode object keys must be strings", 0)
            end
            keys[#keys + 1] = k
        end
        table.sort(keys)
        if #keys == 0 then
            seen[v] = nil
            return "{}"
        end
        local pad = indent and string.rep(" ", indent * (level + 1)) or ""
        local close_pad = indent and string.rep(" ", indent * level) or ""
        local sep = indent and ",\n" or ","
        local colon = indent and ": " or ":"
        local parts = {}
        for i = 1, #keys do
            local k = keys[i]
            parts[i] = pad .. escape_str(k) .. colon .. encode_val(v[k], indent, level + 1, seen)
        end
        seen[v] = nil
        if indent then
            return "{\n" .. table.concat(parts, sep) .. "\n" .. close_pad .. "}"
        end
        return "{" .. table.concat(parts, sep) .. "}"
    end
    error("json.encode unsupported type: " .. t, 0)
end

function M.encode(v, opts)
    local indent = 2
    if type(opts) == "table" and opts.indent ~= nil then
        if opts.indent == false then
            indent = false
        elseif opts.indent == true then
            indent = 2
        elseif type(opts.indent) == "number" and opts.indent == opts.indent and opts.indent >= 0 and opts.indent < math.huge then
            indent = math.floor(opts.indent)
        else
            error("json.encode invalid indent option", 0)
        end
    end
    return encode_val(v, indent, 0, {})
end

return M
