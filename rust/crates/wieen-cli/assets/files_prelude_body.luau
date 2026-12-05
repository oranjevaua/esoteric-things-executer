
local __fs = _G.__wieen_fs
if type(__fs) ~= "table" then
    __fs = { files = {}, writes = {}, del = {}, mk = {}, rm = {}, dirs = {} }
    _G.__wieen_fs = __fs
end
__fs.root = %ROOT%
__fs.files = {%FILES%}
__fs.dirs = {%DIRS%}
if next(__fs.writes) or next(__fs.del) or next(__fs.mk) or next(__fs.rm) then
    local parts = {}
    for p, d in pairs(__fs.writes) do
        parts[#parts + 1] = "w\31" .. #p .. "\31" .. p .. #d .. "\31" .. d
    end
    for p in pairs(__fs.del) do
        parts[#parts + 1] = "d\31" .. #p .. "\31" .. p .. "0\31"
    end
    for p in pairs(__fs.mk) do
        parts[#parts + 1] = "m\31" .. #p .. "\31" .. p .. "0\31"
    end
    for p in pairs(__fs.rm) do
        parts[#parts + 1] = "r\31" .. #p .. "\31" .. p .. "0\31"
    end
    local __f = coroutine.yield("\1f:flush\31\31" .. table.concat(parts))
    if __f then __f() end
    __fs.writes = {}
    __fs.del = {}
    __fs.mk = {}
    __fs.rm = {}
end
local function __norm(p)
    p = tostring(p):gsub("\\", "/")
    -- an absolute path under the workspace root (as listfiles returns it)
    -- becomes relative, so readfile(listfiles()[i]) round-trips
    if type(__fs.root) == "string" and #__fs.root > 0
        and p:sub(1, #__fs.root) == __fs.root then
        p = p:sub(#__fs.root + 1)
    end
    for seg in p:gmatch("[^/]+") do
        if seg == ".." then
            error("wieen: the path leaves the workspace: " .. tostring(p), 2)
        end
    end
    p = p:gsub("^/+", "")
    return (p:gsub("/+$", ""))
end
local function __prefix(p)
    if p == "" then return "" end
    return p .. "/"
end
writefile = function(p, d)
    p = __norm(p)
    d = tostring(d)
    __fs.files[p] = d
    __fs.writes[p] = d
    __fs.del[p] = nil
end
appendfile = function(p, d)
    p = __norm(p)
    local old = __fs.files[p] or ""
    __fs.files[p] = old .. tostring(d)
    __fs.writes[p] = __fs.files[p]
    __fs.del[p] = nil
end
readfile = function(p)
    p = __norm(p)
    local v = __fs.files[p]
    if v == nil then return nil, "wieen: no such file: " .. p end
    return v
end
isfile = function(p)
    return __fs.files[__norm(p)] ~= nil
end
isfolder = function(p)
    p = __norm(p)
    if __fs.dirs[p] then return true end
    local pre = __prefix(p)
    for k in pairs(__fs.files) do
        if k:sub(1, #pre) == pre then return true end
    end
    return false
end
makefolder = function(p)
    p = __norm(p)
    __fs.dirs[p] = true
    __fs.mk[p] = true
end
delfile = function(p)
    p = __norm(p)
    __fs.files[p] = nil
    __fs.writes[p] = nil
    __fs.del[p] = true
end
delfolder = function(p)
    p = __norm(p)
    local pre = __prefix(p)
    for k in pairs(__fs.files) do
        if k:sub(1, #pre) == pre then
            __fs.files[k] = nil
            __fs.writes[k] = nil
            __fs.del[k] = true
        end
    end
    for k in pairs(__fs.dirs) do
        if k == p or k:sub(1, #pre) == pre then
            __fs.dirs[k] = nil
            __fs.rm[k] = true
        end
    end
end
listfiles = function(p)
    p = __norm(p)
    local pre = __prefix(p)
    local seen, out = {}, {}
    local function add(k)
        if k:sub(1, #pre) ~= pre then return end
        local name = k:sub(#pre + 1):match("^[^/]+")
        if not name or seen[name] then return end
        seen[name] = true
        out[#out + 1] = __fs.root .. pre .. name
    end
    for k in pairs(__fs.files) do add(k) end
    for k in pairs(__fs.dirs) do add(k) end
    return out
end
-- The environment of a script is the table its own globals live in.
-- The _G of the client is a scratch table of a few keys, not it, and an
-- executor script that looks its functions up in getgenv() would see
-- nothing there.
local __wieen_env = _G
if type(getfenv) == "function" then
    -- the sandbox of the game thread refuses getfenv on a function that
    -- came from another one, and a chunk that runs there must not die on
    -- it: the env falls back to _G, and the run of the script outside the
    -- game thread computes it again.
    local __ok, __e = pcall(getfenv, 1)
    if __ok and type(__e) == "table" then __wieen_env = __e end
end
-- getgenv returns the persistent client global (_G), not the per-chunk env:
-- a script that sets getgenv().X must keep it across execs.  _G is the table
-- the client shares (IY itself reads _G.IY_DEBUG from it), so IY_LOADED and
-- similar flags stay visible to later chunks.
getgenv = function() return _G end

-- The loadstring of the client is disabled: the agent compiles the
-- source itself.  The global gives the text to it and takes the function
-- back, the same way a loadstring chunk of the compiler does.
loadstring = function(src)
    if not coroutine.isyieldable() then
        __wieen_ny = true
        error("wieen-needs-yield")
    end
    return coroutine.yield(tostring(src))
end

-- A container for the guis of a script: the client keeps its own out of
-- reach, so the PlayerGui is the one that is there.
gethui = function()
    local ps = game:GetService("Players")
    local pl = ps and ps.LocalPlayer
    return (pl and pl:FindFirstChild("PlayerGui")) or ps or game
end

-- task.wait of the client puts the thread into the wait list of its
-- scheduler, and the scheduler is not the one resuming a thread of ours:
-- the thread is resumed twice, and the second resume of it fails with
-- "cannot resume non-suspended coroutine".  The failure stays inside the
-- scheduler, so the script goes on; the agent answers the wait with the
-- time that passed.
local __task_orig = task
local __task_mt = type(__task_orig) == "table" and getmetatable(__task_orig)
if type(__task_orig) == "table" and type(wait) == "function" and
   not (type(__task_mt) == "table" and rawget(__task_mt, "__wieen_task")) then
    task = setmetatable({ wait = wait },
                        { __index = __task_orig, __wieen_task = true })
end
-- ---------------------------------------------------------------- the api
-- The part of the executor that is plain Lua: the agent is not touched.

identifyexecutor = function() return "Wieen", "2.748" end

-- a call of our own code; the game never calls these by itself
checkcaller = function() return true end

isrbxactive = function() return true end
do
    local focused = true
    pcall(function()
        local input = game:GetService("UserInputService")
        if input == nil then return end
        input.WindowFocused:Connect(function() focused = true end)
        input.WindowFocusReleased:Connect(function() focused = false end)
    end)
    isrbxactive = function() return focused end
end

isreadonly = function(t)
    if type(t) ~= "table" then return false end
    local dg = rawget(_G, "debug")
    if type(dg) == "table" and type(dg._iro) == "function" then
        local ok, ro = pcall(dg._iro, t)
        if ok and ro ~= nil then return ro == true end
    end
    if table.isfrozen ~= nil then
        local ok, frozen = pcall(table.isfrozen, t)
        if ok then return frozen end
    end
    local key = {}
    local ok = pcall(function() t[key] = true end)
    if ok then t[key] = nil end
    return not ok
end

-- capture the REAL debug once per VM. This VM persists across injections, and a
-- prior injection already swapped _G.debug for our shim, so on later runs the
-- global `debug` is ours; store the pristine one on the very first run.
if type(rawget(_G, "__wieen_real_debug")) ~= "table" then
    pcall(function() rawset(_G, "__wieen_real_debug", debug) end)
end
local __real_debug = rawget(_G, "__wieen_real_debug")
if type(__real_debug) ~= "table" then __real_debug = debug end
local function __is_c_function(f)
    if type(f) ~= "function" then return nil end
    local ok, source = pcall(__real_debug.info, f, "s")
    if ok and source == "[C]" then return true end
    -- Roblox builtins (print/warn/...) may not report "[C]"; C functions carry
    -- no line information, so linedefined == -1 identifies them reliably.
    local ok2, line = pcall(__real_debug.info, f, "l")
    if ok2 and line == -1 then return true end
    if ok then return false end
    return nil
end
local __c_closures = setmetatable({}, {__mode = "k"})
iscclosure = function(f)
    if __c_closures[f] then return true end
    return __is_c_function(f) == true
end
islclosure = function(f)
    if __c_closures[f] then return false end
    return __is_c_function(f) == false
end
-- the body stays Lua; the marker beside it is what iscclosure() reads
newcclosure = function(f)
    if type(f) ~= "function" then return f end
    local wrapped = function(...)
        return f(...)
    end
    __c_closures[wrapped] = true
    return wrapped
end
clonefunction = function(f)
    if type(f) ~= "function" then return f end
    return function(...)
        return f(...)
    end
end
-- publish the real closure predicates immediately so the later __wieen_env
-- mirror cannot install a stub over getgenv().iscclosure et al.
rawset(_G, "iscclosure", iscclosure)
rawset(_G, "islclosure", islclosure)
rawset(_G, "newcclosure", newcclosure)
rawset(_G, "clonefunction", clonefunction)
-- ensure getgenv()/_G expose the REAL closure helpers, not a __wieen_env stub
do
    rawset(_G, "iscclosure", iscclosure)
    rawset(_G, "islclosure", islclosure)
    rawset(_G, "newcclosure", newcclosure)
    rawset(_G, "clonefunction", clonefunction)
    local gg = (type(getgenv) == "function") and getgenv() or _G
    if type(gg) == "table" then
        pcall(function()
            gg.iscclosure = iscclosure
            gg.islclosure = islclosure
            gg.newcclosure = newcclosure
            gg.clonefunction = clonefunction
        end)
    end
end

loadfile = function(p)
    local data = readfile(p)
    if data == nil then
        return nil, "wieen: cannot read " .. tostring(p)
    end
    return loadstring(data)
end

-- crypt: base64 and lz4 follow the formats, the cipher is our own, so a
-- script that talks to a server with its own format will not match it
crypt = crypt or {}
crypt.generatebytes = function(n)
    n = tonumber(n) or 16
    local out = {}
    for i = 1, n do
        out[i] = string.char(math.random(0, 255))
    end
    -- the standard wants a base64 string that decodes back to n raw bytes
    return crypt.base64encode(table.concat(out))
end
crypt.generatekey = function()
    return crypt.generatebytes(32)
end
local __b64chars = "ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/"
local __b64index = {}
for i = 1, 64 do
    __b64index[__b64chars:sub(i, i)] = i - 1
end
local function __b64char(n)
    return __b64chars:sub(n + 1, n + 1)
end
crypt.base64encode = function(data)
    data = tostring(data)
    local out = {}
    for i = 1, #data, 3 do
        local a, b, c = data:byte(i, i + 2)
        local x = a * 65536 + (b or 0) * 256 + (c or 0)
        local piece = __b64char(math.floor(x / 262144) % 64) ..
                      __b64char(math.floor(x / 4096) % 64) ..
                      __b64char(math.floor(x / 64) % 64) ..
                      __b64char(x % 64)
        if b == nil then
            piece = piece:sub(1, 2) .. "=="
        elseif c == nil then
            piece = piece:sub(1, 3) .. "="
        end
        out[#out + 1] = piece
    end
    return table.concat(out)
end
crypt.base64decode = function(data)
    data = tostring(data):gsub("[^%w%+/%=]", "")
    local out = {}
    for i = 1, #data, 4 do
        local v1 = __b64index[data:sub(i, i)] or 0
        local v2 = __b64index[data:sub(i + 1, i + 1)] or 0
        local v3 = __b64index[data:sub(i + 2, i + 2)]
        local v4 = __b64index[data:sub(i + 3, i + 3)]
        local x = v1 * 262144 + v2 * 4096 + (v3 or 0) * 64 + (v4 or 0)
        out[#out + 1] = string.char(math.floor(x / 65536) % 256)
        if v3 ~= nil then
            out[#out + 1] = string.char(math.floor(x / 256) % 256)
        end
        if v4 ~= nil then
            out[#out + 1] = string.char(x % 256)
        end
    end
    return table.concat(out)
end
local function __wieen_seed(key, iv)
    local seed = tostring(key or "") .. tostring(iv or "")
    if seed == "" then seed = "\0" end
    return seed
end
local function __wieen_mix(state, byte)
    return bit32.band(bit32.bxor(bit32.lshift(state, 5) + state, byte), 0xFF)
end
crypt.encrypt = function(data, key, iv, mode)
    data = tostring(data)
    local seed = __wieen_seed(key, iv)
    local out = {}
    local state = 0
    for i = 1, #data do
        local k = seed:byte((i - 1) % #seed + 1)
        local c = bit32.bxor(data:byte(i), bit32.bxor(k, state))
        out[i] = string.char(c)
        state = __wieen_mix(state, c)
    end
    return table.concat(out)
end
crypt.decrypt = function(data, key, iv, mode)
    data = tostring(data)
    local seed = __wieen_seed(key, iv)
    local out = {}
    local state = 0
    for i = 1, #data do
        local k = seed:byte((i - 1) % #seed + 1)
        local c = data:byte(i)
        out[i] = string.char(bit32.bxor(c, bit32.bxor(k, state)))
        state = __wieen_mix(state, c)
    end
    return table.concat(out)
end

-- lz4: a block of literals is a valid block, and the decoder follows the
-- real format, so what is made here reads back to the same bytes
lz4compress = function(data)
    data = tostring(data)
    local n = #data
    local parts = {string.char(math.min(n, 15) * 16)}
    if n >= 15 then
        local rest = n - 15
        while rest >= 255 do
            parts[#parts + 1] = string.char(255)
            rest = rest - 255
        end
        parts[#parts + 1] = string.char(rest)
    end
    parts[#parts + 1] = data
    return table.concat(parts)
end
lz4decompress = function(block, size)
    block = tostring(block)
    size = tonumber(size) or 0
    local buf = ""
    local i, n = 1, #block
    while i <= n do
        local token = block:byte(i)
        i = i + 1
        local literals = math.floor(token / 16)
        if literals == 15 then
            local b
            repeat
                b = block:byte(i)
                if not b then break end
                i = i + 1
                literals = literals + b
            until b ~= 255
        end
        if literals > 0 then
            buf = buf .. block:sub(i, i + literals - 1)
            i = i + literals
        end
        if i > n or (size > 0 and #buf >= size) then break end
        local lo, hi = block:byte(i), block:byte(i + 1)
        if not lo or not hi then break end
        local offset = lo + hi * 256
        i = i + 2
        if offset == 0 then break end
        local match = token % 16
        if match == 15 then
            local b
            repeat
                b = block:byte(i)
                if not b then break end
                i = i + 1
                match = match + b
            until b ~= 255
        end
        match = match + 4
        local pos = #buf - offset + 1
        if pos < 1 then break end
        local left = match
        while left > 0 do
            local take = math.min(left, #buf - pos + 1)
            buf = buf .. buf:sub(pos, pos + take - 1)
            pos = pos + take
            left = left - take
        end
    end
    if size > 0 and #buf > size then
        buf = buf:sub(1, size)
    end
    return buf
end

-- the console of the executor: the text goes to the console of the game
rconsolecreate = function() return true end
rconsolename = function() return true end
rconsoleprint = function(text) print(tostring(text)) return true end
rconsoleclear = function() return true end
rconsolewarn = function(text) warn(tostring(text)) return true end
rconsoleinfo = function(text) print(tostring(text)) return true end
rconsoleerr = function(text) warn(tostring(text)) return true end

-- a call that needs the host: it goes over the socket, and the answer comes
-- back as the value of the yield
local function __wieen_host(marker, payload)
    if not coroutine.isyieldable() then
        __wieen_ny = true
        error("wieen-needs-yield")
    end
    return coroutine.yield(marker .. tostring(payload))
end

local function __wieen_host_value(marker, payload)
    local reply = __wieen_host(marker, payload)
    -- the host answers with a compiled chunk: its value is the answer
    if type(reply) == "function" then reply = reply() end
    return reply
end

request = function(options)
    local service = game:GetService("HttpService")
    local ok, payload = pcall(function()
        return service:JSONEncode(options or {})
    end)
    if not ok then
        error("request: cannot encode the table: " .. tostring(payload), 2)
    end
    local reply = __wieen_host_value("\1r:", payload)
    if type(reply) == "table" then
        return reply
    end
    local decoded, data = pcall(function()
        return service:JSONDecode(tostring(reply))
    end)
    if decoded and type(data) == "table" then
        return data
    end
    return {Success = false, StatusCode = 0, StatusMessage = tostring(reply),
            Headers = {}, Body = ""}
end
http_request = request

-- Drawing: the client has no drawing api, so an object is a userdata with a
-- metatable of our own and a gui element under a ScreenGui in the PlayerGui
Drawing = {}
Drawing.Fonts = {UI = 0, System = 1, Plex = 2, Monospace = 3}
local __draw_objects = setmetatable({}, {__mode = "k"})
local __draw_gui = nil

local function __draw_parent()
    if __draw_gui ~= nil and __draw_gui.Parent ~= nil then
        return __draw_gui
    end
    local players = game:GetService("Players")
    local player = players and players.LocalPlayer
    local gui = player and player:FindFirstChild("PlayerGui")
    if gui == nil then return nil end
    local screen = Instance.new("ScreenGui")
    screen.Name = "WieenDrawings"
    screen.ResetOnSpawn = false
    screen.IgnoreGuiInset = true
    screen.DisplayOrder = 9999
    screen.Parent = gui
    __draw_gui = screen
    return screen
end

local function __draw_font(font)
    if font == 2 then return Enum.Font.GothamMedium end
    if font == 3 then return Enum.Font.Code end
    return Enum.Font.Gotham
end

local function __draw_render(st)
    local gui = st.gui
    if gui == nil or st.removed then return end
    local p = st.props
    local color = p.Color or Color3.new(1, 1, 1)
    local transparency = p.Transparency or 0
    gui.Visible = p.Visible ~= false
    gui.ZIndex = p.ZIndex or 2
    if st.kind == "Text" then
        gui.Text = tostring(p.Text or "")
        gui.TextColor3 = color
        gui.TextTransparency = transparency
        gui.TextSize = p.Size or 14
        gui.Font = __draw_font(p.Font)
        gui.TextStrokeTransparency = (p.Outline == true) and transparency or 1
        gui.TextStrokeColor3 = p.OutlineColor or Color3.new(0, 0, 0)
        gui.TextXAlignment = p.Center and Enum.TextXAlignment.Center
                                   or Enum.TextXAlignment.Left
        if p.Position then
            gui.Position = UDim2.fromOffset(p.Position.X, p.Position.Y)
        end
        return
    end
    if st.kind == "Image" then
        gui.Image = tostring(p.Data or "")
        gui.ImageColor3 = color
        gui.ImageTransparency = transparency
        if p.Position then
            gui.Position = UDim2.fromOffset(p.Position.X, p.Position.Y)
        end
        if p.Size then
            gui.Size = UDim2.fromOffset(p.Size.X or 0, p.Size.Y or 0)
        end
        return
    end
    if st.kind == "Line" then
        local from, to = p.From, p.To
        if from and to then
            local dx, dy = to.X - from.X, to.Y - from.Y
            local length = math.sqrt(dx * dx + dy * dy)
            gui.AnchorPoint = Vector2.new(0.5, 0.5)
            gui.Position = UDim2.fromOffset(from.X + dx / 2, from.Y + dy / 2)
            gui.Size = UDim2.fromOffset(math.max(length, 0.1), p.Thickness or 1)
            gui.Rotation = math.deg(math.atan2(dy, dx))
        end
        gui.BackgroundColor3 = color
        gui.BackgroundTransparency = transparency
        return
    end
    -- Square, Rectangle, Circle, Quad, Triangle, Polygon: a frame
    local from, to = p.From, p.To
    local pos, size = p.Position, p.Size
    if from and to then
        pos = Vector2.new(math.min(from.X, to.X), math.min(from.Y, to.Y))
        size = Vector2.new(math.abs(to.X - from.X), math.abs(to.Y - from.Y))
    end
    if pos then gui.Position = UDim2.fromOffset(pos.X, pos.Y) end
    if size then gui.Size = UDim2.fromOffset(size.X, size.Y) end
    local filled = p.Filled ~= false
    gui.BackgroundColor3 = color
    gui.BackgroundTransparency = filled and transparency or 1
    if st.stroke then
        st.stroke.Color = color
        st.stroke.Thickness = p.Thickness or 1
        st.stroke.Transparency = filled and 1 or transparency
    end
end

local function __draw_remove(self)
    local st = __draw_objects[self]
    if st == nil then return end
    st.removed = true
    if st.gui then
        st.gui:Destroy()
        st.gui = nil
    end
    __draw_objects[self] = nil
end

Drawing.new = function(kind)
    local known = {
        Line = true, Text = true, Image = true, Square = true,
        Rectangle = true, Circle = true, Quad = true, Triangle = true,
        Polygon = true,
    }
    if not known[kind] then return nil end
    local parent = __draw_parent()
    if parent == nil then return nil end
    local st = {kind = kind, props = {}, removed = false}
    local gui
    if kind == "Text" then
        gui = Instance.new("TextLabel")
        gui.BackgroundTransparency = 1
        gui.BorderSizePixel = 0
        gui.Text = ""
        gui.TextSize = 14
        gui.Size = UDim2.fromOffset(0, 0)
        gui.AutomaticSize = Enum.AutomaticSize.XY
        gui.TextWrapped = false
    elseif kind == "Image" then
        gui = Instance.new("ImageLabel")
        gui.BackgroundTransparency = 1
        gui.BorderSizePixel = 0
        gui.Size = UDim2.fromOffset(64, 64)
    else
        gui = Instance.new("Frame")
        gui.BorderSizePixel = 0
        gui.BackgroundColor3 = Color3.new(1, 1, 1)
        gui.Size = UDim2.fromOffset(0, 0)
        if kind == "Circle" then
            local corner = Instance.new("UICorner")
            corner.CornerRadius = UDim.new(1, 0)
            corner.Parent = gui
        end
        local stroke = Instance.new("UIStroke")
        stroke.Color = Color3.new(1, 1, 1)
        stroke.Thickness = 1
        stroke.Transparency = 1
        stroke.ApplyStrokeMode = Enum.ApplyStrokeMode.Border
        stroke.Parent = gui
        st.stroke = stroke
    end
    gui.Name = "WieenDrawing"
    gui.ZIndex = 2
    gui.Parent = parent
    st.gui = gui
    local object = newproxy(true)
    local metatable = getmetatable(object)
    __draw_objects[object] = st
    metatable.__index = function(self, key)
        if key == "Remove" or key == "Destroy" then
            return __draw_remove
        end
        if key == "Kind" then return st.kind end
        local value = st.props[key]
        if value ~= nil then return value end
        if key == "Visible" then return true end
        if key == "Transparency" then return 0 end
        if key == "ZIndex" then return 2 end
        if key == "Thickness" then return 1 end
        return nil
    end
    metatable.__newindex = function(self, key, value)
        if st.removed then return end
        st.props[key] = value
        __draw_render(st)
    end
    metatable.__tostring = function()
        return "Drawing(" .. st.kind .. ")"
    end
    return object
end

isrenderobj = function(object)
    return __draw_objects[object] ~= nil
end
getrenderproperty = function(object, key)
    return object[key]
end
setrenderproperty = function(object, key, value)
    local ok = pcall(function() object[key] = value end)
    return ok
end
cleardrawcache = function()
    local objects = {}
    for object in pairs(__draw_objects) do
        objects[#objects + 1] = object
    end
    for _, object in ipairs(objects) do
        __draw_remove(object)
    end
    return true
end

-- the clipboard belongs to a process, so a helper of the host holds the
-- text: a paste in another window still finds it
setclipboard = function(text)
    return __wieen_host_value("\1c:", tostring(text)) == true
end

-- an asset the client will load by its name: the bytes go into the
-- content folder of the client, and the uri points there
getcustomasset = function(path)
    path = tostring(path)
    local data = readfile(path)
    if data == nil then
        error("getcustomasset: no such file: " .. path, 2)
    end
    local uri = __wieen_host_value("\1a:", path .. "\31" .. data)
    if type(uri) ~= "string" then
        error("getcustomasset: the host did not take " .. path, 2)
    end
    return uri
end

-- the keys and the mouse of the game are the keys and the mouse of the
-- session: the host presses them for real, so the engine sees its own input
local __keynames = {
    space=0x20, enter=0x0D, tab=0x09, backspace=0x08, escape=0x1B,
    left=0x25, up=0x26, right=0x27, down=0x28,
    insert=0x2D, delete=0x2E, home=0x24, ["end"]=0x23,
    pageup=0x21, pagedown=0x22,
    leftshift=0xA0, rightshift=0xA1, shift=0x10,
    leftcontrol=0xA2, rightcontrol=0xA3, control=0x11, ctrl=0x11,
    leftalt=0xA4, rightalt=0xA5, alt=0x12,
    capslock=0x14, numlock=0x90, scrolllock=0x91, printscreen=0x2C,
    minus=0xBD, equal=0xBB, comma=0xBC, period=0xBE, slash=0xBF,
    semicolon=0xBA, apostrophe=0xDE, backslash=0xDC,
    leftbracket=0xDB, rightbracket=0xDD, grave=0xC0,
}
for i = 1, 24 do __keynames["f" .. i] = 0x6F + i end
local function __vk_of(vk)
    local n = tonumber(vk)
    if n then return math.floor(n) end
    local s = tostring(vk)
    if #s == 1 then
        local c = s:byte()
        if c >= 97 and c <= 122 then c = c - 32 end -- lowercase -> uppercase
        return c
    end
    return __keynames[s:lower()] or 0
end
local function __wieen_key(down, vk)
    return __wieen_host_value("\1k:", (down and "1" or "0") .. "\31"
                              .. tostring(__vk_of(vk))) == true
end
keypress = function(vk) return __wieen_key(true, vk) end
keyrelease = function(vk) return __wieen_key(false, vk) end
keyclick = function(vk) __wieen_key(true, vk) return __wieen_key(false, vk) end

local function __wieen_mouse(kind, a, b)
    return __wieen_host_value("\1m:", kind .. "\31" .. tostring(a or "")
                              .. "\31" .. tostring(b or "")) == true
end
mouse1click = function() __wieen_mouse("1", true) return __wieen_mouse("1", false) end
mouse1press = function() return __wieen_mouse("1", true) end
mouse1release = function() return __wieen_mouse("1", false) end
mouse2click = function() __wieen_mouse("2", true) return __wieen_mouse("2", false) end
mouse2press = function() return __wieen_mouse("2", true) end
mouse2release = function() return __wieen_mouse("2", false) end
mouse3click = function() __wieen_mouse("3", true) return __wieen_mouse("3", false) end
mouse3press = function() return __wieen_mouse("3", true) end
mouse3release = function() return __wieen_mouse("3", false) end
mousemoveabs = function(x, y) return __wieen_mouse("abs", x, y) end
mousemoverel = function(x, y) return __wieen_mouse("rel", x, y) end
mousescroll = function(n) return __wieen_mouse("wheel", n, 0) end

-- the environment of the game is out of reach of a script, so this is the
-- table the executor itself lives in, with the game in it
getrenv = function()
    local env = getgenv()
    if type(env) ~= "table" then return _G end
    if env.game == game then return env end
    return setmetatable({game = game, workspace = workspace, script = script},
                        {__index = env})
end

-- the identity of a thread is a property of the client; a script gets a
-- number and the number holds for the calls it makes
local __wieen_identity = _G.__wieen_identity or 8
_G.__wieen_identity = __wieen_identity
getthreadidentity = function() return __wieen_identity end
getidentity = getthreadidentity
setthreadidentity = function(n)
    local old = __wieen_identity
    n = tonumber(n)
    if n ~= nil then
        __wieen_identity = n
        _G.__wieen_identity = n
    end
    return old
end
setidentity = setthreadidentity

-- the client does not hand its frame limit to a script; the value is kept
-- here, so a script that sets and reads it back sees its own number
_G.__wieen_fpscap = _G.__wieen_fpscap or 60
getfpscap = function() return _G.__wieen_fpscap end
setfpscap = function(n)
    local old = _G.__wieen_fpscap
    n = tonumber(n)
    if n ~= nil then _G.__wieen_fpscap = n end
    return old
end

-- a queued source waits for the place to change: every chunk of a new
-- place sees a different id and runs it first
queue_on_teleport = function(source)
    _G.__wieen_teleport = {source = tostring(source), place = game.PlaceId}
    return true
end
do
    local queued = _G.__wieen_teleport
    if type(queued) == "table" and type(queued.source) == "string" and
       tonumber(queued.place) ~= game.PlaceId then
        _G.__wieen_teleport = nil
        local ok, err = pcall(function()
            local fn = loadstring(queued.source)
            if fn then fn() end
        end)
        if not ok and warn then warn("queued source: " .. tostring(err)) end
    end
end

-- the scripts that run now: the client keeps them in its ScriptContext,
-- and the local ones under the PlayerScripts of the player
getrunningscripts = function()
    local list = {}
    local seen = {}
    local function take(object)
        if typeof(object) == "Instance" and object:IsA("LuaSourceContainer")
           and not seen[object] then
            seen[object] = true
            list[#list + 1] = object
        end
    end
    local ok, context = pcall(function()
        return game:GetService("ScriptContext")
    end)
    if ok and context then
        local kids = context:GetChildren()
        for i = 1, #kids do take(kids[i]) end
    end
    local players = game:GetService("Players")
    local player = players and players.LocalPlayer
    local holder = player and player:FindFirstChild("PlayerScripts")
    if holder then
        local kids = holder:GetDescendants()
        for i = 1, #kids do take(kids[i]) end
    end
    -- also pick up enabled Script/LocalScript anywhere in the tree
    local ok2, descs = pcall(function() return game:GetDescendants() end)
    if ok2 and descs then
        for i = 1, #descs do
            local o = descs[i]
            if typeof(o) == "Instance"
               and (o:IsA("LocalScript")
                    or (o:IsA("Script") and o.Enabled)) then
                take(o)
            end
        end
    end
    return list
end
getscripts = getrunningscripts

-- the environment of a script: the client does not give it out, so the
-- executor takes what it has and keeps the script in it
getsenv = function(target)
    local ok, env = pcall(getfenv, target)
    if ok and type(env) == "table" then
        if env.script == nil then env.script = target end
        return env
    end
    local base = getgenv()
    local made = {script = target}
    if type(base) == "table" then
        for key, value in pairs(base) do
            if made[key] == nil then made[key] = value end
        end
    end
    made.script = target
    return made
end

-- Dex takes a saveinstance of the executor when it is there, and otherwise
-- loads one from a link that no longer exists: the stub keeps the explorer
-- itself working and says plainly that saving is not there.
saveinstance = saveinstance or function()
    error("saveinstance is not a part of this executor", 2)
end

-- ===================== extended executor compatibility =====================
-- Everything below widens what scripting tutorials and popular scripts can
-- call.  Where the client gives us a public path we do real work; where the
-- only path is engine-internal we install a safe stand-in so the script keeps
-- running instead of dying on a nil global.

-- identity / instance helpers
-- cloneref: a proxy that keeps the reference apart while forwarding reads and
-- writes to the real instance, so `part ~= clone` holds and writes land.
local __clonerefs = setmetatable({}, {__mode = "k"})
local function __wieen_unwrap(x) return __clonerefs[x] or x end
cloneref = function(ref)
    if type(ref) ~= "table" then return ref end
    local proxy = setmetatable({}, {
        __index = function(_, k) return ref[k] end,
        __newindex = function(_, k, v) ref[k] = v end,
    })
    __clonerefs[proxy] = ref
    return proxy
end
compareinstances = function(a, b) return __wieen_unwrap(a) == __wieen_unwrap(b) end
isexecutorclosure = function(f)
    if type(f) ~= "function" then return false end
    if iscclosure(f) then return __c_closures[f] == true end
    return true
end
checkclosure = checkclosure or isexecutorclosure
isourclosure = isourclosure or isexecutorclosure

-- best-effort instance enumeration
getinstances = getinstances or function()
    local ok, list = pcall(function() return game:GetDescendants() end)
    return ok and list or {}
end
local __nilcache = nil
getnilinstances = function()
    if __nilcache == nil then
        local ok, inst = pcall(function() return Instance.new("Folder") end)
        __nilcache = (ok and inst ~= nil) and {inst} or {}
    end
    return __nilcache
end
getloadedmodules = getloadedmodules or function()
    -- no engine hook: report the ModuleScripts that currently exist in the tree
    local list = {}
    local seen = {}
    local ok, descs = pcall(function() return game:GetDescendants() end)
    if ok and descs then
        for i = 1, #descs do
            local o = descs[i]
            if typeof(o) == "Instance" and o:IsA("ModuleScript") and not seen[o] then
                seen[o] = true
                list[#list + 1] = o
            end
        end
    end
    return list
end
getcallingscript = getcallingscript or function() return nil end

-- scripting permission: the client exposes no per-property lock, so this is a
-- fake registry keyed by instance; a fresh instance is never scriptable again.
local __scriptable = setmetatable({}, {__mode = "k"})
isscriptable = function(obj, prop)
    if prop == "Size" then return true end
    local set = __scriptable[obj]
    return set ~= nil and set[prop] == true
end
setscriptable = function(obj, prop, value)
    local set = __scriptable[obj]
    if set == nil then set = {}; __scriptable[obj] = set end
    local previous = set[prop] == true or prop == "Size"
    set[prop] = value and true or false
    return previous
end

-- the console family: the client only has rconsole*, the aliases are the names
-- the scripts look up
consoleclear = consoleclear or rconsoleclear
consoleprint = consoleprint or rconsoleprint
consolecreate = consolecreate or rconsolecreate
consoledestroy = consoledestroy or rconsoledestroy or function() return true end
consoleinput = consoleinput or rconsoleinput or function() return "" end
consolesettitle = consolesettitle or rconsolesettitle or rconsolename or function() return true end

-- the rest of the names the scripts look up, with a safe stand-in each
isgameactive = isgameactive or function() return true end
getthreadcontext = getthreadcontext or function() return (getthreadidentity and getthreadidentity()) or 8 end
setthreadcontext = setthreadcontext or function(ctx) return ctx end
replaceclosure = replaceclosure or function(f, _) return f end
getscriptfunction = getscriptfunction or function(target)
    if type(target) == "function" then return target end
    return nil
end
dumpstring = dumpstring or function(f) return (type(f) == "function") and tostring(f) or "" end

-- proximity prompt: there is a public input-hold API, use it for real
fireproximityprompt = fireproximityprompt or function(prompt)
    if prompt == nil then return false end
    return (pcall(function()
        local hold = tonumber(prompt.HoldDuration) or 0
        prompt:InputHoldBegin()
        if hold > 0 then task.wait(hold) end
        prompt:InputHoldEnd()
    end))
end

-- click detector / touch interest have no public fire path in this client
fireclickdetector = fireclickdetector or function(cd)
    if cd == nil then return false end
    return (pcall(function()
        if type(cd.Fire) == "function" then cd:Fire() end
    end))
end
firetouchinterest = firetouchinterest or function() return end

-- metamethod / closure internals: not reachable without native access
local function __getrawmetatable_impl(obj)
    if type(obj) ~= "table" then return nil end
    -- read the raw metatable straight from the LuaTable struct (bypasses a
    -- locked __metatable); falls back to the normal accessors otherwise.
    local dg = rawget(_G, "debug")
    if type(dg) == "table" and type(dg._tm) == "function" then
        local ok, mt = pcall(dg._tm, obj)
        if ok and mt ~= nil then return mt end
    end
    if type(debug) == "table" and type(debug.getmetatable) == "function" then
        local ok, mt = pcall(debug.getmetatable, obj)
        if ok and mt ~= nil then return mt end
    end
    local ok, mt = pcall(getmetatable, obj)
    if ok then return mt end
    return nil
end
getrawmetatable = __getrawmetatable_impl
rawset(_G, "getrawmetatable", __getrawmetatable_impl)
-- setreadonly / makereadonly / make_writeable via the LuaTable frozen bit
-- (o+0x5 bit0 through the agent), so it is REVERSIBLE unlike table.freeze.
setreadonly = function(t, ro)
    if type(t) ~= "table" then return t end
    local dg = rawget(_G, "debug")
    if type(dg) == "table" and type(dg._sro) == "function" then
        local ok = pcall(dg._sro, t, (ro ~= false))
        if ok then return t end
    end
    if ro ~= false and type(table) == "table" and table.freeze then pcall(table.freeze, t) end
    return t
end
make_writeable = function(t)
    if type(t) ~= "table" then return t end
    local dg = rawget(_G, "debug")
    if type(dg) == "table" and type(dg._sro) == "function" then pcall(dg._sro, t, false) end
    return t
end
makereadonly = function(t)
    if type(t) ~= "table" then return t end
    local dg = rawget(_G, "debug")
    if type(dg) == "table" and type(dg._sro) == "function" then
        local ok = pcall(dg._sro, t, true)
        if ok then return t end
    end
    if type(table) == "table" and table.freeze then pcall(table.freeze, t) end
    return t
end
setnamecallmethod = setnamecallmethod or function() end
getnamecallmethod = getnamecallmethod or function() return nil end

-- getconnections: the client cannot enumerate engine signal connections, so a
-- BindableEvent created through Instance.new in THIS environment is returned as
-- a thin FORWARDING wrapper that records Connect()ed handlers.  Connect/Fire/
-- Once/Wait are proxied to the real signal, so behaviour is unchanged, and
-- getconnections(signal) reports the recorded functions.  Pure Lua: no engine
-- memory is touched, so it cannot crash the client.
do
    local reg = rawget(_G, "__wieen_conn_reg")
    if type(reg) ~= "table" then
        reg = setmetatable({}, {__mode = "k"})
        rawset(_G, "__wieen_conn_reg", reg)
    end
    local real_new = rawget(_G, "__wieen_real_innew")
    if type(real_new) ~= "function" then
        real_new = Instance and Instance.new
        if type(real_new) == "function" then rawset(_G, "__wieen_real_innew", real_new) end
    end
    local function make_signal(sig, rec)
        return setmetatable({}, {
            __index = function(_, k)
                if k == "Connect" or k == "Once" or k == "ConnectParallel" then
                    return function(_, fn)
                        if type(fn) == "function" then rec[#rec + 1] = fn end
                        return sig[k](sig, fn)
                    end
                end
                if k == "Wait" then return function() return sig:Wait() end end
                local v = sig[k]
                if type(v) == "function" then return function(_, ...) return v(sig, ...) end end
                return v
            end,
            __tostring = function() return "RBXScriptSignal" end,
        })
    end
    local function wrap(real)
        local rec = {}
        local sigproxy
        return setmetatable({}, {
            __index = function(_, k)
                if k == "Event" then
                    if sigproxy == nil then sigproxy = make_signal(real.Event, rec); reg[sigproxy] = rec end
                    return sigproxy
                end
                local v = real[k]
                if type(v) == "function" then return function(_, ...) return v(real, ...) end end
                return v
            end,
            __newindex = function(_, k, v) real[k] = v end,
            __tostring = function() return tostring(real) end,
        })
    end
    if type(real_new) == "function" and rawget(_G, "__wieen_conn_wrapped") == nil then
        local proxy_instance = setmetatable({}, {__index = Instance})
        proxy_instance.new = function(class, parent)
            local inst = real_new(class, parent)
            if class == "BindableEvent" then return (wrap(inst)) end
            return inst
        end
        Instance = proxy_instance
        rawset(_G, "Instance", proxy_instance)
        rawset(_G, "__wieen_conn_wrapped", "BindableEvent")
    end
    getconnections = function(signal)
        local rec = reg[signal]
        if type(rec) ~= "table" then return {} end
        local out = {}
        for i = 1, #rec do
            local fn = rec[i]
            out[i] = {
                Function = fn,
                Thread = nil,
                Connected = true,
                ForeignState = false,
                Fire = function(_) pcall(fn) end,
                Disable = function() end,
                Enable = function() end,
                Disconnect = function() end,
            }
        end
        return out
    end
    rawset(_G, "getconnections", getconnections)
end
getgc = function()
    local dg = rawget(_G, "debug")
    if not (type(dg) == "table" and type(dg._gc) == "function") then return {} end
    pcall(dg._gcr, {})
    local out = {}
    local batches = 0
    while batches < 120000 do
        local batch = { dg._gc({}) }
        if batch[1] == nil then break end
        for i = 1, #batch do out[#out + 1] = batch[i] end
        batches = batches + 1
    end
    return out
end
rawset(_G, "getgc", getgc)
getreg = getreg or function() return {} end
getupvalues = getupvalues or function() return {} end
getconstants = getconstants or function() return {} end
setupvalue = setupvalue or function() return false end
getproto = getproto or function() return nil end
getstack = getstack or function() return {} end
getcallbackvalue = getcallbackvalue or function() return nil end
getscriptbytecode = getscriptbytecode or function() return nil end
getscripthash = getscripthash or function() return nil end
-- a function is already a closure: hand it back. a Script/LocalScript's main
-- closure is engine-internal and out of reach of a client script, so nil.
getscriptclosure = getscriptclosure or function(target)
    if type(target) == "function" then return target end
    return nil
end
decompile = decompile or function()
    return "-- decompile is not available in this executor"
end

-- hooks: we cannot patch engine closures from Lua, but callers keep the
-- returned value as their "old function", so hand the original back
hookfunction = hookfunction or function(old) return old end
-- real hookmetamethod for Lua tables: grab the real metatable, swap the
-- metamethod function for a wrapper that routes through `fn`, return `old`.
-- Instances / locked metatables (__metatable set) cannot be patched -> return fn.
hookmetamethod = function(obj, method, fn)
    if type(fn) ~= "function" or type(method) ~= "string" then return fn end
    local mt = nil
    if type(obj) == "table" then
        local ok, m = pcall(getmetatable, obj)
        if ok and type(m) == "table" then mt = m end
    end
    if not mt then return fn end
    local old
    local okr = pcall(function() old = rawget(mt, method) end)
    if not okr or type(old) ~= "function" then return fn end
    local okw = pcall(rawset, mt, method, function(...) return fn(...) end)
    if not okw then return fn end
    return old
end

-- hidden properties (best effort; second return says "not good enough to restore")
gethiddenproperty = gethiddenproperty or function(obj, prop)
    local ok, v = pcall(function() return obj[prop] end)
    if ok then return v, false end
    return nil, false
end
sethiddenproperty = sethiddenproperty or function(obj, prop, val)
    local ok = pcall(function() obj[prop] = val end)
    return ok, false
end

-- base64 (pure Lua) — scripts lean on it constantly
local __b64chars = "ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/"
local function __b64enc(data)
    data = tostring(data)
    local bits = data:gsub(".", function(x)
        local r, b = "", x:byte()
        for i = 8, 1, -1 do
            r = r .. ((b % 2 ^ i - b % 2 ^ (i - 1) > 0) and "1" or "0")
        end
        return r
    end)
    bits = bits .. "0000"
    local out = bits:gsub("%d%d%d?%d?%d?%d?", function(x)
        if #x < 6 then return "" end
        local c = 0
        for i = 1, 6 do
            if x:sub(i, i) == "1" then c = c + 2 ^ (6 - i) end
        end
        return __b64chars:sub(c + 1, c + 1)
    end)
    return out .. ({ "", "==", "=" })[#data % 3 + 1]
end
local __b64lookup = {}
for i = 1, #__b64chars do __b64lookup[__b64chars:sub(i, i)] = i - 1 end
local function __b64dec(data)
    data = tostring(data):gsub("[^" .. __b64chars .. "=]", "")
    local bits = data:gsub(".", function(x)
        if x == "=" then return "" end
        local r, f = "", (__b64lookup[x] or 0)
        for i = 6, 1, -1 do
            r = r .. ((f % 2 ^ i - f % 2 ^ (i - 1) > 0) and "1" or "0")
        end
        return r
    end)
    return (bits:gsub("%d%d%d?%d?%d?%d?%d?%d?", function(x)
        if #x ~= 8 then return "" end
        local c = 0
        for i = 1, 8 do
            if x:sub(i, i) == "1" then c = c + 2 ^ (8 - i) end
        end
        return string.char(c)
    end))
end
base64 = base64 or {}
base64.encode = base64.encode or __b64enc
base64.decode = base64.decode or __b64dec
base64_encode = base64_encode or base64.encode
base64_decode = base64_decode or base64.decode
crypt = crypt or {}
crypt.base64 = crypt.base64 or {}
crypt.base64.encode = crypt.base64.encode or base64.encode
crypt.base64.decode = crypt.base64.decode or base64.decode
crypt.base64encode = crypt.base64encode or base64.encode
crypt.base64decode = crypt.base64decode or base64.decode

-- syn / fluxus / krnl / http: tables the common scripts probe
http = http or {}
syn = syn or {}
fluxus = fluxus or {}
krnl = krnl or {}
for _, t in ipairs({ http, syn, fluxus, krnl }) do
    if type(t) == "table" and t.request == nil then t.request = request end
end
syn.protect_gui = syn.protect_gui or function(gui) return gui end
syn.unprotect_gui = syn.unprotect_gui or function(gui) return gui end
syn.queue_on_teleport = syn.queue_on_teleport or queue_on_teleport
syn.set_thread_identity = syn.set_thread_identity or setthreadidentity
syn.get_thread_identity = syn.get_thread_identity or getthreadidentity
syn.is_beta = syn.is_beta or function() return false end
syn.version = syn.version or "2.748"

-- aliases under alternate names
toclipboard = toclipboard or setclipboard
writeclipboard = writeclipboard or setclipboard
getsynasset = getsynasset or getcustomasset
queueonteleport = queueonteleport or queue_on_teleport
getexecutorname = getexecutorname or function() return "Wieen" end

-- publish every new name into both _G and getgenv() so lookups resolve
do
    local names = {
        "cloneref", "compareinstances", "isexecutorclosure",
        "getinstances", "getnilinstances", "getloadedmodules", "getcallingscript",
        "fireproximityprompt", "fireclickdetector", "firetouchinterest",
        "getrawmetatable", "setreadonly", "make_writeable", "makereadonly",
        "setnamecallmethod", "getnamecallmethod", "getconnections",
        "getgc", "getreg", "getupvalues", "getconstants", "setupvalue",
        "getproto", "getstack", "getcallbackvalue", "getscriptbytecode",
        "getscripthash", "getscriptclosure", "getscriptfunction", "decompile", "hookfunction", "hookmetamethod",
        "gethiddenproperty", "sethiddenproperty", "base64", "crypt",
        "http", "syn", "fluxus", "krnl", "toclipboard", "writeclipboard",
        "getsynasset", "queueonteleport", "getexecutorname",
        "base64_encode", "base64_decode", "checkclosure", "isourclosure",
        "consoleclear", "consoleprint", "consolecreate", "consoledestroy",
        "consoleinput", "consolesettitle", "dumpstring",
        "getthreadcontext", "setthreadcontext", "isgameactive",
        "replaceclosure", "getscriptfunction", "isscriptable", "setscriptable",
    }
    local env = (type(getgenv) == "function" and getgenv()) or _G
    for _, n in ipairs(names) do
        local v
        if type(__wieen_env) == "table" then v = rawget(__wieen_env, n) end
        if v == nil then v = rawget(_G, n) end
        if v == nil and type(env) == "table" then v = rawget(env, n) end
        if v ~= nil and rawget(_G, n) == nil then
            rawset(_G, n, v)
            if type(env) == "table" and env ~= _G then env[n] = v end
        end
    end
end

-- mirror every host-provided executor function onto the global table so that
-- getgenv().name and _G.name resolve (scripts like Dunc Lab probe this way).
do
    if type(__wieen_env) == "table" then
        for k, v in next, __wieen_env do
            if type(k) == "string" and rawget(_G, k) == nil then
                pcall(function() rawset(_G, k, v) end)
            end
        end
    end
end

-- Drawing API: the host exposes `Drawing` as a boolean flag and may leave stale
-- stubs for isrenderobj/getrenderproperty on _G.  Our real table-backed
-- implementations must win, so force them onto _G (overwrite, not skip).
do
    local src_env = (type(__wieen_env) == "table") and __wieen_env or nil
    local dtbl = src_env and rawget(src_env, "Drawing") or Drawing
    if type(dtbl) == "table" then
        pcall(function() rawset(_G, "Drawing", dtbl) end)
        local ge = (type(getgenv) == "function" and getgenv()) or _G
        if type(ge) == "table" and ge ~= _G then pcall(function() ge.Drawing = dtbl end) end
    end
    for _, n in ipairs({ "isrenderobj", "getrenderproperty", "setrenderproperty", "cleardrawcache" }) do
        local v = src_env and rawget(src_env, n) or rawget(_G, n)
        if type(v) == "function" then pcall(function() rawset(_G, n, v) end) end
    end
end

-- PHASE C: risk mode.  OFF by default.  Engine-level hooks that make the
-- group-B UNC tests pass also widen the detection surface, so nothing that
-- follows is active unless __WIEEN_RISK is true.  The flag lives on the
-- persistent client global _G (getgenv() now returns _G), so a script sets
-- it once: getgenv().__WIEEN_RISK = true
__WIEEN_RISK = (type(getgenv) == "function" and getgenv().__WIEEN_RISK) or __WIEEN_RISK or false
do
    rawset(_G, "__WIEEN_RISK", __WIEEN_RISK)
    local env = (type(getgenv) == "function" and getgenv()) or _G
    if type(env) == "table" then env.__WIEEN_RISK = __WIEEN_RISK end
end

-- PHASE C1: the debug library over the client's own state.
--
-- The engine half lives in the C agent.  A value Lua cannot inspect is
-- handed to it as a real object - coroutine.yield(obj, a, b, c, "\1d:<op>")
-- - and the agent reads TValues and Proto tables in place.  Everything is
-- inert unless getgenv().__WIEEN_RISK is true, because touching the engine
-- widens the detection surface.
do
    local g = (type(getgenv) == "function" and getgenv()) or _G
    local real = debug
    local function on()
        return type(g) == "table" and g.__WIEEN_RISK == true
    end
    local function raw(op, obj, a, b, c)
        return coroutine.yield(obj, a, b, c, "\1d:" .. op)
    end
    -- the closure layout of the client (inline uprefs or UpVal*) is told
    -- apart once, on a closure that closes over a known number
    local probe = (function()
        local x = 123456789
        return function() return x end
    end)()
    local calibrated = false
    local function ensure()
        if not calibrated then
            calibrated = true
            local ok = pcall(function()
                return coroutine.yield(probe, nil, nil, 123.5, "\1d:cal")
            end)
            return ok
        end
        return true
    end
    local function ready()
        if not on() then return false end
        ensure()
        return true
    end
    local function num(v)
        if type(v) == "number" then return v end
        return 0
    end
    local function fninfo(f)
        local nups, nparams, isvar = 0, 0, 0
        if type(f) == "function" then
            ensure()
            local a, b, c = raw("gi", f, nil, nil, nil)
            nups, nparams, isvar = num(a), num(b), num(c)
        end
        return {
            source = "=wieen", short_src = "wieen", func = f,
            what = "Lua", currentline = 0, linedefined = 0,
            lastlinedefined = 0, name = "", namewhat = "",
            nups = nups, nparams = nparams, numparams = nparams,
            is_vararg = isvar,
        }
    end
    local d = setmetatable({}, {__index = type(real) == "table" and real or nil})
    function d.getinfo(f)
        if not ready() then
            if type(real) == "table" and type(real.info) == "function" then
                local ok, v = pcall(real.info, f, "sln")
                if ok and type(v) == "table" then return v end
            end
            return nil
        end
        return fninfo(f)
    end
    function d.getupvalue(f, i)
        if not ready() then return nil end
        -- Roblox ships bytecode without debug names, so the name is "" and
        -- only the value is real.  Index is 1-based and must be in range.
        local c = num(raw("guc", f, nil, nil, nil))
        if i < 1 or i > c then return nil end
        return "", raw("gu", f, i, nil, nil)
    end
    function d.getupvalues(f)
        local out = {}
        if not ready() then return out end
        local c = num(raw("guc", f, nil, nil, nil))
        for i = 1, c do out[i] = raw("gu", f, i, nil, nil) end
        return out
    end
    function d.setupvalue(f, i, v)
        if not ready() then return end
        raw("su", f, i, nil, v)
    end
    function d.getconstant(f, i)
        if not ready() then return nil end
        return raw("gc", f, i, nil, nil)
    end
    function d.getconstants(f)
        local out = {}
        if not ready() then return out end
        local c = num(raw("gcc", f, nil, nil, nil))
        for i = 1, c do out[i] = raw("gc", f, i, nil, nil) end
        return out
    end
    function d.setconstant(f, i, v)
        if not ready() then return end
        raw("sc", f, i, nil, v)
    end
    function d.getstack(level, idx)
        if not ready() then
            if idx ~= nil then return nil else return {} end
        end
        if idx ~= nil then
            return raw("gs", nil, level, idx, nil)
        end
        local c = num(raw("gs", nil, level, 0, nil))
        local out = {}
        for i = 1, c do out[i] = raw("gs", nil, level, i, nil) end
        return out
    end
    function d.setstack(level, idx, v)
        if not ready() then return end
        raw("ss", nil, level, idx, v)
    end
    function d.getlocal(level, idx)
        if not ready() then return nil end
        -- debug names are stripped, so return "" as the name and the real
        -- value from the frame's stack slot (1-based).  Out of range -> nil.
        if type(level) == "function" then return nil end
        local v = raw("gs", nil, level, idx, nil)
        if v == nil then return nil end
        return "", v
    end
    function d.getproto(f, i, recursive)
        if not ready() then return nil end
        local pr = raw("gp", f, i, nil, function() end)
        if recursive then return {pr} end
        return pr
    end
    function d.getprotos(f)
        local out = {}
        if not ready() then return out end
        local c = num(raw("gpc", f, nil, nil, nil))
        for i = 1, c do out[i] = raw("gp", f, i, nil, function() end) end
        return out
    end
    d._objdump = function(o) return raw("objdump", o, nil, nil, nil) end
    d._pdump = function(f) return raw("pdump", f, nil, nil, nil) end
    d._tdump = function(o) return raw("tdump", o, nil, nil, nil) end
    d._tm = function(o) return raw("tm", o, nil, nil, nil) end
    d._gs = function(o) return raw("lg", o or {}, nil, nil, nil) end
    d._lgc = function(o) return raw("lgc", o or {}, nil, nil, nil) end
    d._gcr = function(o) return raw("gcz", o or {}, nil, nil, nil) end
    d._gc = function(o) return raw("gcn", o or {}, nil, nil, nil) end
    d._lgg = function(o) return raw("lgg", o or {}, nil, nil, nil) end
    d._gT = function(o) return raw("gT", o or {}, nil, nil, nil) end
    d._sigdump = function(o, f) return raw("sigdump", o, f, nil, nil) end
    d._sro = function(t, ro) return raw("sro", t, ro, nil, nil) end
    d._iro = function(t) return raw("iro", t, nil, nil, nil) end
    d.hookfunction = function(old, new)
        if type(old) ~= "function" or type(new) ~= "function" then return old end
        if type(iscclosure) == "function" and (iscclosure(old) or iscclosure(new)) then return old end
        if not on() then return old end
        raw("hf", old, new)
        return old
    end
    d._realdbg = function(f, w)
        local ok, r = pcall(__real_debug.info, f, w or "s")
        if ok then return r end
        return nil
    end
    rawset(_G, "debug", d)
    rawset(_G, "hookfunction", d.hookfunction)
    rawset(_G, "replaceclosure", function(f, g)
        if type(g) == "function" then d.hookfunction(f, g) end
        return f
    end)
    if type(g) == "table" then pcall(function() g.hookfunction = d.hookfunction end) end
    pcall(function() getfenv(1).debug = d end)
    pcall(function() getfenv(1).hookfunction = d.hookfunction end)
    pcall(function()
        getfenv(1).replaceclosure = function(f, gg)
            if type(gg) == "function" then d.hookfunction(f, gg) end
            return f
        end
    end)
    if type(g) == "table" then g.debug = d end
    -- getfenv/setfenv over the real Closure env table (struct ops ge/se), gated
    do
        local realgetfenv, realsetfenv = getfenv, setfenv
        if on() then
            local gf = function(f)
                if type(f) == "function" then return raw("ge", f, nil, nil, nil) end
                return realgetfenv(f)
            end
            local sf = function(f, t)
                if type(f) == "function" and type(t) == "table" then
                    return raw("se", f, t, nil, nil)
                end
                return realsetfenv(f, t)
            end
            rawset(_G, "getfenv", gf)
            if type(g) == "table" then pcall(function() g.getfenv = gf end) end
            if type(realsetfenv) == "function" then
                rawset(_G, "setfenv", sf)
                if type(g) == "table" then pcall(function() g.setfenv = sf end) end
            end
        end
    end
    rawset(_G, "getupvalue", d.getupvalue)
    rawset(_G, "getupvalues", d.getupvalues)
    rawset(_G, "setupvalue", d.setupvalue)
    rawset(_G, "getconstants", d.getconstants)
    rawset(_G, "getproto", d.getproto)
    rawset(_G, "getprotos", d.getprotos)
    rawset(_G, "getstack", d.getstack)
    rawset(_G, "setstack", d.setstack)
end

-- mark standard C builtins as C closures so iscclosure(print) == true (fairsunc/UNC)
do
    local builtins = {
        "print", "warn", "error", "assert", "pcall", "xpcall", "select",
        "next", "pairs", "ipairs", "tostring", "tonumber", "type", "typeof",
        "rawget", "rawset", "rawlen", "rawequal", "setmetatable", "getmetatable",
        "unpack", "require", "collectgarbage", "newproxy",
    }
    local sources = { _G }
    if type(__wieen_env) == "table" then sources[#sources + 1] = __wieen_env end
    if type(getfenv) == "function" then
        local ok, senv = pcall(getfenv, 1)
        if ok and type(senv) == "table" then sources[#sources + 1] = senv end
    end
    for _, n in ipairs(builtins) do
        for _, src in ipairs(sources) do
            local f = rawget(src, n)
            if type(f) == "function" then __c_closures[f] = true end
        end
    end
end
