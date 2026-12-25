-- Edit Prompt, Rewind, selective code revert, undo banner, and Esc-Esc prompt picker.

local ds = require("@ds")
local Icon = require("@ds/icon")
local ComposerAtoms = require("@ds/composer_atoms")
local store = require("@app/screens/chat/store")
local shared = require("@app/screens/chat/shared")

local M = {}

export type UndoState = {
	chat: string,
	op_id: string,
	removed_count: number,
}

export type PendingEdit = {
	chat: string,
	entry: string,
	head: string,
	epoch: number,
	token: string,
	revert_paths: { string },
	removed_count: number,
}

local undo_state = ui.state("chat_rewind_undo", nil :: UndoState?)
local undo_busy = ui.state("chat_rewind_undo_busy", false)
local undo_dismissed = ui.state("chat_rewind_undo_dismissed", "")

local modal_open = ui.state("chat_rewind_modal_open", false)
local modal_mode = ui.state("chat_rewind_modal_mode", "rewind" :: "rewind" | "edit")
local modal_chat = ui.state("chat_rewind_modal_chat", nil :: string?)
local modal_loading = ui.state("chat_rewind_modal_loading", false)
local modal_applying = ui.state("chat_rewind_modal_applying", false)
local modal_error = ui.state("chat_rewind_modal_error", nil :: string?)
local modal_preview = ui.state("chat_rewind_modal_preview", nil :: any)
local selected_paths = ui.state("chat_rewind_selected_paths", {} :: { [string]: boolean })

local picker_open = ui.state("chat_rewind_picker_open", false)
local picker_chat = ui.state("chat_rewind_picker_chat", nil :: string?)

local pending_edit = ui.state("chat_rewind_pending_edit", nil :: PendingEdit?)

local DOUBLE_ESC_MS = 450
local MAX_PICKER_PROMPTS = 25
local last_esc_at = 0
local preview_seq = 0

local function error_text(err: any): string
	if type(err) == "table" and err.message ~= nil then
		return tostring(err.message)
	elseif type(err) == "string" and err ~= "" then
		return err
	end
	return ui.t("chat.rewind.failed"):get()
end

local function basename(path: string): string
	return string.match(path, "[^/\\]+$") or path
end

local function selected_list(preview: any, picks: { [string]: boolean }): { string }
	local out: { string } = {}
	if type(preview) ~= "table" or type(preview.files) ~= "table" then
		return out
	end
	for _, f in preview.files do
		if f.status ~= "unsupported" and type(f.path) == "string" and picks[f.path] == true then
			table.insert(out, f.path)
		end
	end
	return out
end

local function count_selected(preview: any, picks: { [string]: boolean }): number
	local n = 0
	if type(preview) ~= "table" or type(preview.files) ~= "table" then
		return 0
	end
	for _, f in preview.files do
		if f.status ~= "unsupported" and type(f.path) == "string" and picks[f.path] == true then
			n += 1
		end
	end
	return n
end

local function stage_edit(chat_id: string, preview: any, paths: { string })
	local prompt = if type(preview.promptText) == "string" then preview.promptText else ""
	local removed = if type(preview.removedCount) == "number" then preview.removedCount else 0
	pending_edit:set({
		chat = chat_id,
		entry = tostring(preview.targetEntryId or ""),
		head = tostring(preview.expectedHeadEntryId or ""),
		epoch = if type(preview.rewindEpoch) == "number" then preview.rewindEpoch else 0,
		token = tostring(preview.previewToken or ""),
		revert_paths = paths,
		removed_count = removed,
	})
	modal_open:set(false)
	modal_loading:set(false)
	modal_applying:set(false)
	modal_error:set(nil)
	ComposerAtoms.apply(shared.text, shared.atoms, prompt, {}, nil, #prompt)
	if type(preview.attachmentPaths) == "table" and #preview.attachmentPaths > 0 then
		local files: { any } = {}
		for _, p in preview.attachmentPaths do
			if type(p) == "string" and p ~= "" then
				table.insert(files, { path = p, name = basename(p) })
			end
		end
		if #files > 0 then
			shared.attach_files(files)
		end
	end
	ui.after(0, function()
		shared.focus:add(1)
	end)
end

local function apply_rewind_choice(chat_id: string, preview: any, paths: { string })
	if modal_applying:peek() then
		return
	end
	modal_applying:set(true)
	modal_error:set(nil)
	local op_id = store.new_id()
	store.rewind_apply({
		chat = chat_id,
		entry = tostring(preview.targetEntryId or ""),
		head = tostring(preview.expectedHeadEntryId or ""),
		epoch = if type(preview.rewindEpoch) == "number" then preview.rewindEpoch else 0,
		token = tostring(preview.previewToken or ""),
		revert_paths = paths,
		op_id = op_id,
	}):after(function(res: any)
		modal_applying:set(false)
		modal_open:set(false)
		modal_preview:set(nil)
		selected_paths:set({})
		if type(res) == "table" and res.canUndo == true and type(res.opId) == "string" then
			undo_dismissed:set("")
			undo_state:set({
				chat = chat_id,
				op_id = res.opId,
				removed_count = if type(res.removedCount) == "number" then res.removedCount else 0,
			})
		else
			M.refresh(chat_id)
		end
	end, function(err: any)
		modal_applying:set(false)
		modal_error:set(error_text(err))
	end)
end

function M.refresh(chat_id: string?)
	if not chat_id or chat_id == "" then
		undo_state:set(nil)
		return
	end
	store.rewind_state(chat_id):after(function(res: any)
		local s = store.session:peek()
		if s and s.id ~= chat_id then
			return
		end
		if type(res) == "table" and res.canUndo == true and type(res.undoOpId) == "string" and res.undoOpId ~= "" then
			undo_state:set({
				chat = chat_id,
				op_id = res.undoOpId,
				removed_count = if type(res.undoRemovedCount) == "number" then res.undoRemovedCount else 0,
			})
		else
			local cur = undo_state:peek()
			if cur and cur.chat == chat_id then
				undo_state:set(nil)
			end
		end
	end, function()
		local cur = undo_state:peek()
		if cur and cur.chat == chat_id then
			undo_state:set(nil)
		end
	end)
end

function M.clear_undo_for(chat_id: string?)
	local cur = undo_state:peek()
	if cur and (not chat_id or cur.chat == chat_id) then
		undo_state:set(nil)
	end
end

function M.pending_for(chat_id: string?): PendingEdit?
	local p = pending_edit:get()
	if p and chat_id and p.chat == chat_id then
		return p
	end
	return nil
end

function M.peek_pending_for(chat_id: string?): PendingEdit?
	local p = pending_edit:peek()
	if p and chat_id and p.chat == chat_id then
		return p
	end
	return nil
end

function M.clear_pending_edit(chat_id: string?)
	local p = pending_edit:peek()
	if p and (not chat_id or p.chat == chat_id) then
		pending_edit:set(nil)
	end
end

function M.edit_notice(chat_id: string?): any
	local p = M.pending_for(chat_id)
	if not p then
		return nil
	end
	local count = #p.revert_paths
	local text = if count > 0
		then ui.t("chat.rewind.editing_with_files", { n = count }):get()
		else ui.t("chat.rewind.editing_chat_only"):get()
	return {
		tone = "info",
		text = text,
		action = ui.t("chat.rewind.cancel_edit"):get(),
		dismissable = true,
	}
end

local function open_mode(chat_id: string, entry_id: string, mode: "rewind" | "edit")
	preview_seq += 1
	local seq = preview_seq
	modal_chat:set(chat_id)
	modal_mode:set(mode)
	modal_error:set(nil)
	modal_preview:set(nil)
	selected_paths:set({})
	modal_applying:set(false)
	picker_open:set(false)

	local s = store.session:peek()
	if s and s.id == chat_id and s.running == true then
		modal_loading:set(false)
		modal_error:set(ui.t("chat.rewind.stop_first"):get())
		modal_open:set(true)
		return
	end

	if mode == "rewind" then
		modal_loading:set(true)
		modal_open:set(true)
	else
		modal_loading:set(false)
	end
	store.rewind_preview(chat_id, entry_id):after(function(res: any)
		if seq ~= preview_seq then
			return
		end
		if mode == "rewind" and not modal_open:peek() then
			return
		end
		if type(res) ~= "table" or type(res.previewToken) ~= "string" then
			modal_loading:set(false)
			modal_error:set(ui.t("chat.rewind.failed"):get())
			modal_open:set(true)
			return
		end
		local files = if type(res.files) == "table" then res.files else {}
		local picks: { [string]: boolean } = {}
		for _, f in files do
			if f.defaultSelected == true and f.status ~= "unsupported" and type(f.path) == "string" then
				picks[f.path] = true
			end
		end
		if mode == "edit" and #files == 0 and res.overlapWarning ~= true then
			stage_edit(chat_id, res, {})
			return
		end
		selected_paths:set(picks)
		modal_preview:set(res)
		modal_loading:set(false)
		modal_open:set(true)
	end, function(err: any)
		if seq ~= preview_seq then
			return
		end
		modal_loading:set(false)
		modal_error:set(error_text(err))
		modal_open:set(true)
	end)
end

function M.open_rewind(chat_id: string, entry_id: string)
	open_mode(chat_id, entry_id, "rewind")
end

function M.open_edit(chat_id: string, entry_id: string)
	open_mode(chat_id, entry_id, "edit")
end

function M.commit_pending_edit(chat_id: string, on_ready: () -> (), on_err: (err: string) -> ())
	local pending = M.peek_pending_for(chat_id)
	if not pending then
		on_ready()
		return
	end
	store.rewind_apply({
		chat = pending.chat,
		entry = pending.entry,
		head = pending.head,
		epoch = pending.epoch,
		token = pending.token,
		revert_paths = pending.revert_paths,
		op_id = store.new_id(),
	}):after(function(res: any)
		M.clear_pending_edit(chat_id)
		M.clear_undo_for(chat_id)
		local marker = if type(res) == "table" and type(res.markerEntryId) == "string" and res.markerEntryId ~= ""
			then res.markerEntryId
			else nil
		if not marker then
			on_ready()
			return
		end
		local waited = 0
		local function wait_marker()
			if store.messages:index_of("id", marker) ~= nil or waited >= 800 then
				on_ready()
				return
			end
			waited += 25
			ui.after(25, wait_marker)
		end
		wait_marker()
	end, function(err: any)
		M.clear_pending_edit(chat_id)
		on_err(error_text(err))
	end)
end

local function has_user_messages(): boolean
	local n = store.messages:len()
	for i = n, 1, -1 do
		local m = store.messages:at(i)
		if m and m.role == "user" then
			return true
		end
	end
	return false
end

function M.handle_escape(chat_id: string?, running: boolean, find_open: boolean): boolean
	if modal_open:peek() then
		if not modal_applying:peek() then
			modal_open:set(false)
		end
		return true
	end
	if picker_open:peek() then
		picker_open:set(false)
		return true
	end
	if M.peek_pending_for(chat_id) then
		M.clear_pending_edit(chat_id)
		return true
	end
	if running or find_open or not chat_id or chat_id == "" then
		last_esc_at = 0
		return false
	end
	local now = ui.now()
	if last_esc_at > 0 and (now - last_esc_at) <= DOUBLE_ESC_MS then
		last_esc_at = 0
		if has_user_messages() then
			picker_chat:set(chat_id)
			picker_open:set(true)
			return true
		end
		return false
	end
	last_esc_at = now
	return false
end

local function perform_undo(u: UndoState)
	if undo_busy:peek() then
		return
	end
	undo_busy:set(true)
	store.rewind_undo(u.chat, u.op_id):after(function()
		undo_busy:set(false)
		M.clear_undo_for(u.chat)
		M.refresh(u.chat)
	end, function()
		undo_busy:set(false)
		M.refresh(u.chat)
	end)
end

function M.UndoBanner(chat_id: () -> string?): Node
	return ui.presence(function(): string?
		local id = chat_id()
		local u = undo_state:get()
		local s = store.session:get()
		if not id or not u or u.chat ~= id then
			return nil
		end
		if s and s.id == id and s.running == true then
			return nil
		end
		if undo_dismissed:get() == u.op_id then
			return nil
		end
		return u.op_id
	end, function(): Node
		return ds.Banner {
			tone = "info",
			edge = true,
			icon = "restart",
			title = function(): string
				local u = undo_state:get()
				local n = if u then u.removed_count else 0
				return ui.t("chat.rewind.undo_banner", { n = n }):get()
			end,
			action = {
				label = ui.t("chat.rewind.undo"),
				primary = true,
				on_click = function()
					local u = undo_state:peek()
					if u then
						perform_undo(u)
					end
				end,
			},
			on_dismiss = function()
				local u = undo_state:peek()
				if u then
					undo_dismissed:set(u.op_id)
				end
			end,
		}
	end)
end

local function action_label(action: string?): string
	if action == "delete" then
		return ui.t("chat.rewind.action_delete"):get()
	elseif action == "recreate" then
		return ui.t("chat.rewind.action_recreate"):get()
	end
	return ui.t("chat.rewind.action_restore"):get()
end

local function status_badge(status: string?): (string?, "neutral" | "warning")
	if status == "conflict" then
		return ui.t("chat.rewind.status_conflict"):get(), "warning"
	elseif status == "overlap" then
		return ui.t("chat.rewind.status_overlap"):get(), "warning"
	elseif status == "unsupported" then
		return ui.t("chat.rewind.status_unsupported"):get(), "neutral"
	end
	return nil, "neutral"
end

function M.Modal(): Node
	local function set_file(path: string, on: boolean)
		local next = table.clone(selected_paths:peek())
		next[path] = if on then true else nil
		selected_paths:set(next)
	end

	local function run_choice(revert_all_selected: boolean)
		local chat_id = modal_chat:peek()
		local preview = modal_preview:peek()
		if not chat_id or type(preview) ~= "table" then
			return
		end
		local paths = if revert_all_selected then selected_list(preview, selected_paths:peek()) else {}
		if modal_mode:peek() == "edit" then
			stage_edit(chat_id, preview, paths)
		else
			apply_rewind_choice(chat_id, preview, paths)
		end
	end

	return ds.Dialog {
		open = modal_open,
		size = "md",
		icon = "restart",
		dismissable = true,
		hold = function(): boolean
			return modal_applying:get()
		end,
		title = function(): string
			return if modal_mode:get() == "edit"
				then ui.t("chat.rewind.edit_title"):get()
				else ui.t("chat.rewind.title"):get()
		end,
		body = function(): string
			local preview = modal_preview:get()
			if type(preview) == "table" and type(preview.removedCount) == "number" then
				return ui.t("chat.rewind.removed_summary", { n = preview.removedCount }):get()
			end
			return if modal_loading:get() then ui.t("chat.rewind.loading"):get() else ""
		end,
		cancel = ui.t("common.cancel"),
		aside = {
			label = function(): string
				return if modal_mode:get() == "edit"
					then ui.t("chat.rewind.edit_chat_only"):get()
					else ui.t("chat.rewind.chat_only"):get()
			end,
			disabled = function(): boolean
				return modal_loading:get() or modal_applying:get() or modal_preview:get() == nil or modal_error:get() ~= nil
			end,
			keep_open = true,
			on_click = function()
				run_choice(false)
			end,
		},
		confirm = {
			label = function(): string
				local preview = modal_preview:get()
				local n = count_selected(preview, selected_paths:get())
				if modal_mode:get() == "edit" then
					return if n > 0
						then ui.t("chat.rewind.edit_and_revert", { n = n }):get()
						else ui.t("chat.rewind.edit_chat_only"):get()
				end
				return if n > 0
					then ui.t("chat.rewind.rewind_and_revert", { n = n }):get()
					else ui.t("chat.rewind.confirm"):get()
			end,
			busy = function(): boolean
				return modal_applying:get()
			end,
			disabled = function(): boolean
				return modal_loading:get() or modal_applying:get() or modal_preview:get() == nil or modal_error:get() ~= nil
			end,
			keep_open = true,
			on_click = function()
				run_choice(true)
			end,
		},
		build = function(): Node
			return ui.column {
				w_full = true,
				gap = "$space.3",
				ui.presence(function(): string?
					return modal_error:get()
				end, function(err: string): Node
					return ds.Callout {
						tone = "danger",
						title = err,
					}
				end),
				ui.presence(function(): string?
					local preview = modal_preview:get()
					if type(preview) ~= "table" then
						return nil
					end
					if preview.overlapWarning == true then
						return ui.t("chat.rewind.overlap_warning"):get()
					elseif preview.coverage == "partial" then
						return ui.t("chat.rewind.coverage_partial"):get()
					elseif preview.coverage == "none" then
						return ui.t("chat.rewind.coverage_none"):get()
					end
					return nil
				end, function(msg: string): Node
					return ds.Callout {
						tone = "warning",
						title = msg,
					}
				end),
				ui.presence(function(): string?
					local preview = modal_preview:get()
					if modal_loading:get() or type(preview) ~= "table" then
						return nil
					end
					local files = if type(preview.files) == "table" then preview.files else {}
					return if #files > 0 then "files" else "none"
				end, function(state: string): Node
					if state == "none" then
						return ui.text {
							ui.t("chat.rewind.no_files"),
							text_size = "$font.size.sm",
							color = "$text.secondary",
							wrap = true,
						}
					end
					local preview = modal_preview:peek()
					local files = if type(preview) == "table" and type(preview.files) == "table" then preview.files else {}
					local rows: { Node } = {}
					for _, f in files do
						local path = tostring(f.path or "")
						local unsupported = f.status == "unsupported"
						local st_label, st_tone = status_badge(f.status)
						table.insert(rows, ui.row {
							w_full = true,
							items = "start",
							gap = "$space.2",
							py = "$space.1",
							ds.Checkbox {
								value = function(): boolean
									return not unsupported and selected_paths:get()[path] == true
								end,
								disabled = unsupported,
								on_change = function(on: boolean)
									set_file(path, on)
								end,
								bare = true,
								name = path,
							},
							ui.column {
								grow = 1,
								min_w = 0,
								gap = "$zeron.space.hair",
								ui.row {
									w_full = true,
									items = "center",
									gap = "$space.2",
									ui.text {
										path,
										literal = true,
										font = "$font.mono",
										text_size = "$font.size.sm",
										color = if unsupported then "$text.tertiary" else "$text.primary",
										truncate = true,
										grow = 1,
										min_w = 0,
									},
									ds.Badge {
										action_label(f.action),
										tone = "neutral",
										size = "sm",
									},
									if st_label
										then ds.Badge {
											st_label,
											tone = st_tone,
											size = "sm",
										}
										else nil,
								},
								if type(f.reason) == "string" and f.reason ~= ""
									then ui.text {
										f.reason,
										literal = true,
										text_size = "$font.size.xs",
										color = "$text.secondary",
										wrap = true,
									}
									else nil,
							},
						})
					end
					return ui.column {
						w_full = true,
						gap = "$space.1",
						table.unpack(rows),
					}
				end),
			}
		end,
	}
end

local function single_line(text: string): string
	local s = string.gsub(text, "%s+", " ")
	return (string.gsub(s, "^%s*(.-)%s*$", "%1"))
end

function M.PickerModal(): Node
	return ds.Dialog {
		open = picker_open,
		size = "md",
		icon = "clock-circle",
		title = ui.t("chat.rewind.picker_title"),
		cancel = ui.t("common.cancel"),
		dismissable = true,
		build = function(): Node
			local rows: { Node } = {}
			local chat_id = picker_chat:get()
			local n = store.messages:len()
			local shown = 0
			for i = n, 1, -1 do
				local m = store.messages:at(i)
				if m and m.role == "user" then
					shown += 1
					if shown > MAX_PICKER_PROMPTS then
						break
					end
					local entry_id = m.id
					local label = single_line(m.text or "")
					if label == "" then
						label = ui.t("ds.transcript.you"):get()
					end
					table.insert(rows, ui.row {
						w_full = true,
						items = "center",
						gap = "$space.2",
						py = "$space.1",
						ui.column {
							grow = 1,
							min_w = 0,
							gap = "$zeron.space.hair",
							ui.text {
								label,
								literal = true,
								text_size = "$font.size.sm",
								color = "$text.primary",
								truncate = true,
							},
							if m.at
								then ui.text {
									m.at,
									literal = true,
									text_size = "$font.size.xs",
									color = "$text.secondary",
								}
								else nil,
						},
						ds.Button {
							ui.t("chat.rewind.action_edit"),
							size = "sm",
							tone = "ghost",
							icon = "pen",
							on_click = function()
								if chat_id then
									M.open_edit(chat_id, entry_id)
								end
							end,
						},
						ds.Button {
							ui.t("chat.rewind.action_rewind"),
							size = "sm",
							tone = "ghost",
							icon = "restart",
							on_click = function()
								if chat_id then
									M.open_rewind(chat_id, entry_id)
								end
							end,
						},
					})
				end
			end
			if #rows == 0 then
				return ui.text {
					ui.t("chat.rewind.no_prompts"),
					text_size = "$font.size.sm",
					color = "$text.secondary",
				}
			end
			return ui.column {
				w_full = true,
				gap = "$space.1",
				table.unpack(rows),
			}
		end,
	}
end

return M
