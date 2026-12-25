-- A project's file or folder as Zeron mentions it in a prompt (crates/proto file_mentions.rs `local_file_link`): `[name](zeron-file:path)`, the name's brackets es

local M = {}

function M.link(path: string, dir: boolean?): string
	local bare = string.gsub(path, "/+$", "")
	local name = string.match(bare, "([^/]+)$") or bare
	local label = string.gsub(name, "[\\%[%]`]", function(c: string): string
		return "\\" .. c
	end)
	local target = string.gsub(bare .. (if dir then "/" else ""), "[^%w%-%._~/]", function(c: string): string
		return string.format("%%%02X", string.byte(c))
	end)
	return `[{label}](zeron-file:{target})`
end

function M.path_of(link: string): string?
	local target = string.match(link, "^zeron%-file:(.+)$")
	if not target then
		return nil
	end
	local ok = true
	local path = string.gsub(target, "%%(%x%x)", function(h: string): string
		return string.char(tonumber(h, 16) :: number)
	end)
	local bare = string.gsub(path, "/$", "")
	if bare == "" or string.find(bare, "//", 1, true) then
		ok = false
	end
	for part in string.gmatch(bare, "[^/]+") do
		if part == "." or part == ".." then
			ok = false
		end
	end
	if not ok or string.sub(path, 1, 1) == "/" or string.find(path, "\\", 1, true) then
		return nil
	end
	return path
end

export type Resolved = { path: string, line: number?, column: number?, end_line: number?, outside: boolean? }

local function decode(raw: string): string?
	local bad = false
	local out = string.gsub(raw, "%%(..)", function(h: string): string
		local n = if string.match(h, "^%x%x$") then tonumber(h, 16) else nil
		if not n then
			bad = true
			return ""
		end
		return string.char(n)
	end)
	if bad or not utf8.len(out) then
		return nil
	end
	return out
end

local function encode(path: string): string
	return (string.gsub(path, "[^%w%-%._~/]", function(c: string): string
		return string.format("%%%02X", string.byte(c))
	end))
end

local function clean(path: string): boolean
	if string.find(path, "[\\%?%c]") then
		return false
	end
	local index = 0
	for part in string.gmatch(path .. "/", "([^/]*)/") do
		index += 1
		if (part == "" and index ~= 1) or part == "." or part == ".." then
			return false
		end
	end
	return true
end

local function file_name(path: string): string
	return string.match(path, "([^/]*)$") or path
end

local function positive(v: string): number?
	local n = if string.match(v, "^%d+$") then tonumber(v) else nil
	return if n and n > 0 then n else nil
end

local function line_column(v: string): (number?, number?)
	local line, column = string.match(v, "^(%d+)C(%d+)$")
	if line then
		return tonumber(line), tonumber(column)
	end
	if string.match(v, "^%d+$") then
		return tonumber(v), nil
	end
	return nil, nil
end

local function fragment(target: string): (string | false, number?, number?, number?)
	local path_, frag_ = string.match(target, "^(.*)#([^#]*)$")
	if not path_ or not frag_ then
		return target, nil, nil, nil
	end
	local path, frag = path_ :: string, frag_ :: string
	if frag == "" then
		return path, nil, nil, nil
	end
	if string.find(frag, "/", 1, true) then
		return target, nil, nil, nil
	end
	local rest = string.match(frag, "^L(.*)$") :: string?
	if not rest then
		return path, nil, nil, nil
	end
	local start = string.match(rest, "^([^%-]*)%-") :: string?
	local finish = string.match(rest, "^[^%-]*%-(.*)$") :: string?
	local line, column = line_column(start or rest)
	if not line then
		return path, nil, nil, nil
	end
	if line == 0 or column == 0 then
		return false, nil, nil, nil
	end
	if finish then
		local e, ec = line_column((string.match(finish, "^L(.*)$") :: string?) or finish)
		if not e then
			return path, nil, nil, nil
		end
		if e < line or ec == 0 then
			return false, nil, nil, nil
		end
		return path, line, column, if e > line then e else nil
	end
	return path, line, column, nil
end

local function suffix(target: string): (string | false, number?, number?, number?)
	local before_ = string.match(target, "^(.*):[^:]*$") :: string?
	if not before_ then
		return target, nil, nil, nil
	end
	local before = before_ :: string
	local last = string.sub(target, #before + 2)
	local a = string.match(last, "^([^%-]*)%-") :: string?
	local b = string.match(last, "^[^%-]*%-(.*)$") :: string?
	if a and b then
		if not string.match(a, "^%d+$") or not string.match(b, "^%d+$") then
			return target, nil, nil, nil
		end
		local start, finish = tonumber(a) :: number, tonumber(b) :: number
		if start == 0 or finish < start then
			return false, nil, nil, nil
		end
		return before, start, nil, if finish > start then finish else nil
	end
	if string.match(last, "^%d+$") and tonumber(last) == 0 then
		return false, nil, nil, nil
	end
	local n = positive(last)
	if not n then
		return target, nil, nil, nil
	end
	local before2 = string.match(before, "^(.*):[^:]*$") :: string?
	if before2 then
		local mid = string.sub(before, #before2 + 2)
		local line = positive(mid)
		if line then
			return before2, line, n, nil
		end
		if string.match(mid, "^%d+$") and tonumber(mid) == 0 then
			return false, nil, nil, nil
		end
	end
	return before, n, nil, nil
end

local function strip_verbatim(root: string): string
	local stripped = string.gsub(root, "^\\\\%?\\", "")
	stripped = string.gsub(stripped, "^//%?/", "")
	return stripped
end

local function is_win_root(root: string?): boolean
	if root == nil then
		return false
	end
	local clean_root = strip_verbatim(root)
	return string.match(clean_root, "^%a:[/\\]") ~= nil or string.match(clean_root, "^%a:$") ~= nil
end

local function strip_win_slash(path: string): string
	return (string.gsub(path, "^/(%a:/)", "%1"))
end

local function inside(path: string, root: string?): string?
	if not root or root == "" then
		return nil
	end
	local r = string.gsub(root, "/+$", "")
	if string.sub(path, 1, #r + 1) == r .. "/" then
		local rest = string.sub(path, #r + 2)
		return if rest ~= "" then rest else nil
	end
	if is_win_root(root) then
		local wr = string.gsub(string.gsub(strip_verbatim(root :: string), "\\", "/"), "/+$", "")
		local wp = strip_win_slash(path)
		if string.lower(string.sub(wp, 1, #wr + 1)) == string.lower(wr .. "/") then
			local rest = string.sub(wp, #wr + 2)
			return if rest ~= "" then rest else nil
		end
	end
	return nil
end

function M.chip(target: string, root: string?): boolean
	local r = M.resolve(target, root)
	return r ~= nil and not r.outside
end

function M.resolve(target: string, root: string?): Resolved?
	target = string.match(target, "^%s*(.-)%s*$") or target
	if target == "" then
		return nil
	end
	local mention = string.match(target, "^zeron%-file:(.*)$")
	if mention then
		local path = decode(mention)
		if not path or encode(path) ~= mention or string.sub(path, -1) == "/" or string.find(path, ":", 1, true) or not clean(path) or string.sub(path, 1, 1) == "/" then
			return nil
		end
		return { path = path }
	end
	local file_url = string.sub(target, 1, 7) == "file://"
	local raw = target
	local win_abs = false
	if file_url then
		local rest = string.sub(target, 8)
		if string.sub(rest, 1, 1) ~= "/" or string.find(rest, "?", 1, true) then
			return nil
		end
		if string.match(rest, "^/%a:[/\\]") ~= nil then
			rest = string.gsub(rest, "\\", "/")
		end
		raw = rest
	elseif string.find(target, "://", 1, true) or string.sub(target, 1, 7) == "mailto:" then
		return nil
	elseif is_win_root(root) and string.match(target, "^%a:[/\\]") ~= nil then
		win_abs = true
		raw = "/" .. string.gsub(target, "\\", "/")
	else
		if is_win_root(root) and string.find(raw, "\\", 1, true) and string.match(raw, "^%a:") == nil then
			raw = string.gsub(raw, "\\", "/")
		end
		raw = string.gsub(raw, "^%./+", "")
	end
	local p1, line1, column1, end1 = fragment(raw)
	if not p1 then
		return nil
	end
	local p2, line2, column2, end2 = suffix(p1)
	if not p2 then
		return nil
	end
	local path = if string.find(p2, "%", 1, true) then (decode(p2) or p2) else p2
	if path == "" or not clean(path) then
		return nil
	end
	local line, column = line1 or line2, column1 or column2
	local end_line = if line1 then end1 else end2
	if string.sub(path, 1, 1) == "/" then
		if #path == 1 or string.sub(path, 1, 2) == "//" or string.sub(path, -1) == "/" or (not file_url and not win_abs and not string.find(file_name(path), ".", 1, true)) then
			return nil
		end
		local rel = inside(path, root)
		if rel then
			return { path = rel, line = line, column = column, end_line = end_line }
		end
		local outside_path = if string.match(path, "^/%a:/") then strip_win_slash(path) else path
		return { path = outside_path, line = line, column = column, end_line = end_line, outside = true }
	end
	if file_url or string.sub(path, 1, 1) == "~" or string.match(path, "^%a[%w%+%-%.]*:") then
		return nil
	end
	if not string.find(file_name(path), ".", 1, true) then
		return nil
	end
	return { path = path, line = line, column = column, end_line = end_line }
end

local CODE_EXTS: { [string]: boolean } = {
	md = true, mdx = true, markdown = true,
	py = true, pyw = true, pyi = true,
	rs = true,
	ts = true, tsx = true, js = true, jsx = true, mjs = true, cjs = true,
	json = true, jsonc = true, toml = true, yaml = true, yml = true,
	luau = true, lua = true,
	sh = true, bash = true, zsh = true, ps1 = true, psm1 = true, cmd = true, bat = true,
	sql = true, html = true, htm = true, css = true, scss = true, less = true,
	txt = true, log = true, csv = true, tsv = true, xml = true, ini = true, cfg = true, conf = true, env = true,
	cpp = true, cc = true, cxx = true, c = true, h = true, hpp = true, hh = true,
	go = true, java = true, kt = true, kts = true, cs = true, rb = true, php = true, swift = true, zig = true,
	vue = true, svelte = true, astro = true, prisma = true, graphql = true, gql = true, proto = true,
	dockerfile = true, makefile = true,
	png = true, jpg = true, jpeg = true, gif = true, webp = true, svg = true, pdf = true,
}

function M.code_link(text: string, root: string?): string?
	local trimmed = string.match(text, "^%s*(.-)%s*$") or ""
	if trimmed == "" or #trimmed > 260 then
		return nil
	end
	if string.find(trimmed, `[%s"'%(%)%[%]%c%*%?|<>%;=$]`) then
		return nil
	end
	local r = M.resolve(trimmed, root)
	if not r then
		return nil
	end
	local ext = string.match(file_name(r.path), "%.([^%./]+)$")
	if not ext or not CODE_EXTS[string.lower(ext)] then
		return nil
	end
	return trimmed
end

return M
