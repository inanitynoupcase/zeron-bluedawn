-- Smart resolution for missing workspace file links: exact basename search inside the current workspace and on-demand peer search across registered spaces and peer search roots.

local api = require("@app/screens/files/api")
local paths = require("@app/screens/files/paths")

local M = {}

local SEARCH_CAP = 200
local MAX_PEER_PROJECTS = 12

export type Candidate = { path: string, dir: boolean? }
export type LocalResult = {
	kind: "unique" | "ambiguous" | "missing",
	path: string?,
	matches: { Candidate }?,
	incomplete: boolean?,
}
export type PeerHit = {
	device: string,
	device_name: string,
	space: string,
	root: string?,
	label: string,
	path: string,
}
export type PeerSearchResult = {
	configured: boolean,
	incomplete: boolean,
	hits: { PeerHit },
}

local function normalize(p: string): string
	local s = string.gsub(p, "\\", "/")
	s = string.gsub(s, "^%./+", "")
	s = string.gsub(s, "/+$", "")
	return s
end

local function split_lower(p: string): { string }
	local out: { string } = {}
	for part in string.gmatch(normalize(p), "[^/]+") do
		table.insert(out, string.lower(part))
	end
	return out
end

local function is_backup(lower_path: string): boolean
	return string.sub(lower_path, 1, 8) == "backups/"
		or string.sub(lower_path, 1, 7) == "backup/"
		or string.find(lower_path, "/backups/", 1, true) ~= nil
		or string.find(lower_path, "/backup/", 1, true) ~= nil
end

function M.is_relative(path: string): boolean
	if path == "" then
		return false
	end
	if string.sub(path, 1, 1) == "/" or string.sub(path, 1, 2) == "\\\\" then
		return false
	end
	if string.match(path, "^%a:[/\\]") ~= nil then
		return false
	end
	return true
end

function M.is_file_not_found(err_msg: string): boolean
	local m = string.lower(err_msg or "")
	if string.find(m, "chat not found", 1, true)
		or string.find(m, "space not found", 1, true)
		or string.find(m, "root not found", 1, true)
		or string.find(m, "offline", 1, true)
		or string.find(m, "denied", 1, true)
		or string.find(m, "authorization", 1, true)
		or string.find(m, "permission", 1, true)
		or string.find(m, "another device", 1, true)
	then
		return false
	end
	return string.find(m, "file not found", 1, true) ~= nil
		or string.find(m, "no such file", 1, true) ~= nil
		or string.find(m, "cannot find the file", 1, true) ~= nil
		or string.find(m, "cannot find the path", 1, true) ~= nil
		or string.find(m, "os error 2", 1, true) ~= nil
		or string.find(m, "os error 3", 1, true) ~= nil
		or m == "not found"
end

function M.rank_matches(query: string, entries: { Candidate }): ({ Candidate }, number)
	local qparts = split_lower(query)
	local qbase = qparts[#qparts]
	if not qbase or qbase == "" then
		return {}, 0
	end
	type Scored = { entry: Candidate, tail: number, bak: boolean, depth: number, len: number, lower: string }
	local scored: { Scored } = {}
	for _, e in entries do
		if not e.dir then
			local norm = normalize(e.path)
			local eparts = split_lower(norm)
			local ebase = eparts[#eparts]
			if ebase == qbase then
				local tail = 0
				while tail < #qparts and tail < #eparts do
					if qparts[#qparts - tail] == eparts[#eparts - tail] then
						tail += 1
					else
						break
					end
				end
				if #qparts == 1 or tail == #qparts then
					local lower = string.lower(norm)
					table.insert(scored, {
						entry = { path = norm, dir = false },
						tail = tail,
						bak = is_backup(lower),
						depth = math.max(0, #eparts - 1),
						len = #norm,
						lower = lower,
					})
				end
			end
		end
	end
	table.sort(scored, function(a: Scored, b: Scored): boolean
		if a.tail ~= b.tail then
			return a.tail > b.tail
		end
		if a.bak ~= b.bak then
			return not a.bak
		end
		if a.depth ~= b.depth then
			return a.depth < b.depth
		end
		if a.len ~= b.len then
			return a.len < b.len
		end
		return a.lower < b.lower
	end)
	local out: { Candidate } = {}
	for _, s in scored do
		table.insert(out, s.entry)
	end
	return out, #qparts
end

function M.resolve_local(target: api.Target, path: string, cb: (LocalResult) -> ())
	local base = paths.base_name(normalize(path))
	if base == "" then
		cb({ kind = "missing" })
		return
	end
	api.search(target, base):after(function(raw: any)
		local list: { Candidate } = if type(raw) == "table" then raw else {}
		local incomplete = #list >= SEARCH_CAP
		local ranked, qlen = M.rank_matches(path, list)
		if #ranked == 0 then
			cb({ kind = "missing", incomplete = incomplete })
			return
		end
		local qparts = split_lower(path)
		local first_parts = split_lower(ranked[1].path)
		local all_match = qlen <= 1 or (#first_parts >= #qparts)
		if #ranked == 1 and not incomplete and all_match then
			cb({ kind = "unique", path = ranked[1].path })
			return
		end
		cb({ kind = "ambiguous", matches = ranked, incomplete = incomplete })
	end, function()
		cb({ kind = "missing" })
	end)
end

function M.search_peer(
	device_id: string,
	device_name: string,
	query_path: string,
	peer_projects: { any },
	cb: (PeerSearchResult) -> ()
)
	local clean_query = normalize(query_path)
	local base = paths.base_name(clean_query)
	if base == "" then
		cb({ configured = false, incomplete = false, hits = {} })
		return
	end
	local projects: { any } = {}
	for _, p in peer_projects do
		if p.device == device_id and #projects < MAX_PEER_PROJECTS then
			table.insert(projects, p)
		end
	end
	local remaining = 1 + #projects
	local configured = false
	local incomplete = false
	local space_hits: { PeerHit } = {}
	local root_hits: { PeerHit } = {}

	local function finish()
		remaining -= 1
		if remaining > 0 then
			return
		end
		local seen: { [string]: boolean } = {}
		local combined: { PeerHit } = {}
		for _, h in space_hits do
			local key = string.lower(normalize((h.root or "") .. "/" .. h.path))
			if not seen[key] then
				seen[key] = true
				table.insert(combined, h)
			end
		end
		for _, h in root_hits do
			local key = string.lower(normalize((h.root or "") .. "/" .. h.path))
			if not seen[key] then
				seen[key] = true
				table.insert(combined, h)
			end
		end
		table.sort(combined, function(a: PeerHit, b: PeerHit): boolean
			local al, bl = string.lower(a.path), string.lower(b.path)
			local ab, bb = is_backup(al), is_backup(bl)
			if ab ~= bb then
				return not ab
			end
			local ad = select(2, string.gsub(a.path, "/", "/"))
			local bd = select(2, string.gsub(b.path, "/", "/"))
			if ad ~= bd then
				return ad < bd
			end
			return al < bl
		end)
		cb({
			configured = configured or (#projects > 0),
			incomplete = incomplete,
			hits = combined,
		})
	end

	api.find_peer(device_id, clean_query, 50):after(function(res: any)
		if type(res) == "table" then
			if res.configured then
				configured = true
			end
			if res.complete == false then
				incomplete = true
			end
			for _, m in res.matches or {} do
				table.insert(root_hits, {
					device = device_id,
					device_name = device_name,
					space = "peer-root:" .. tostring(m.root_id),
					root = tostring(m.root_path or m.root_label or ""),
					label = tostring(m.root_label or m.root_id),
					path = tostring(m.path),
				})
			end
		end
		finish()
	end, function()
		finish()
	end)

	for _, proj in projects do
		local target: api.Target = { device = device_id, space = proj.id, root = proj.path }
		api.search(target, base):after(function(raw: any)
			local list: { Candidate } = if type(raw) == "table" then raw else {}
			if #list >= SEARCH_CAP then
				incomplete = true
			end
			local ranked = M.rank_matches(clean_query, list)
			for _, m in ranked do
				table.insert(space_hits, {
					device = device_id,
					device_name = device_name,
					space = proj.id,
					root = proj.path,
					label = proj.name or paths.base_name(proj.path or ""),
					path = m.path,
				})
			end
			finish()
		end, function()
			finish()
		end)
	end
end

return M
