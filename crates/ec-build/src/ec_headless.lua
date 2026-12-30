-- exileCompanion: funciones extra sobre headless.lua de Path of Assistant (MIT).
-- Se carga en el mismo bloque que headless.lua, así que ve sus locales (mainObject, json,
-- currentBuild, pickStats). Solo lee la build cargada, salvo ec_set_active, que cambia el
-- conjunto activo como el desplegable de PoB2. Nunca escribe archivos.

local function ecSets(order, sets, active, fallback)
	local out = { }
	for i, id in ipairs(order or { }) do
		local set = sets and sets[id]
		out[#out + 1] = { id = id, title = (set and set.title) or (fallback .. " " .. i), active = id == active }
	end
	return out
end

local function ecMainSkill(build)
	local group = build.skillsTab and build.skillsTab.socketGroupList[build.mainSocketGroup or 1]
	if not group then return nil end
	if group.displayLabel then return group.displayLabel end
	for _, gem in ipairs(group.gemList or { }) do
		if gem.gemData and not gem.gemData.grantedEffect.support then return gem.gemData.name end
	end
	return group.label
end

function ec_character()
	local build = currentBuild()
	if not build or not build.calcsTab then
		return json.encode({ ok = false, error = "No hay build cargada." })
	end
	local spec = build.spec or (build.treeTab and build.treeTab.specList[build.treeTab.activeSpec])
	local specs = { }
	for i, s in ipairs(build.treeTab and build.treeTab.specList or { }) do
		specs[#specs + 1] = { id = i, title = s.title or ("Árbol " .. i), active = i == build.treeTab.activeSpec }
	end
	local ascend = spec and spec.curAscendClassName
	if ascend == "None" then ascend = nil end
	return json.encode({
		ok = true,
		class = spec and spec.curClassName or "",
		ascendancy = ascend,
		level = build.characterLevel,
		main_skill = ecMainSkill(build),
		item_sets = ecSets(build.itemsTab.itemSetOrderList, build.itemsTab.itemSets, build.itemsTab.activeItemSetId, "Equipo"),
		skill_sets = ecSets(build.skillsTab.skillSetOrderList, build.skillsTab.skillSets, build.skillsTab.activeSkillSetId, "Habilidades"),
		tree_specs = specs,
	})
end

-- argText: { items = id?, skills = id?, tree = índice? }
function ec_set_active(argText)
	local build = currentBuild()
	if not build or not build.calcsTab then
		return json.encode({ ok = false, error = "No hay build cargada." })
	end
	local args = json.decode(argText) or { }
	if args.tree and build.treeTab.specList[args.tree] then build.treeTab:SetActiveSpec(args.tree) end
	if args.items and build.itemsTab.itemSets[args.items] then build.itemsTab:SetActiveItemSet(args.items) end
	if args.skills and build.skillsTab.skillSets[args.skills] then build.skillsTab:SetActiveSkillSet(args.skills) end
	build.modFlag, build.buildFlag = true, true
	runCallback("OnFrame")
	return json.encode({ ok = true, stats = pickStats(build.calcsTab.mainOutput) })
end

-- Grupos de gemas sin calcular nada (poa_skills calcula el DPS de cada grupo).
-- Atributo dominante de una gema (círculo de color, spec 009): "str", "dex", "int" o "". Global, como
-- las demás ec_*: el bloque ya va justo de locales.
function ec_gem_attr(d)
	if not d then return "" end
	local s, x, i = d.reqStr or 0, d.reqDex or 0, d.reqInt or 0
	if s == 0 and x == 0 and i == 0 then return "" end
	if s >= x and s >= i then return "str" elseif x >= i then return "dex" else return "int" end
end

function ec_gems()
	local build = currentBuild()
	if not build or not build.skillsTab then
		return json.encode({ ok = false, error = "No hay build cargada." })
	end
	local groups = { }
	for index, group in ipairs(build.skillsTab.socketGroupList) do
		local entry = {
			index = index, main = index == build.mainSocketGroup, enabled = group.enabled and true or false,
			label = group.displayLabel or group.label, slot = group.slot, from_item = group.source ~= nil, gems = { },
		}
		for _, gem in ipairs(group.gemList) do
			local data = gem.gemData
			entry.gems[#entry.gems + 1] = {
				name = data and data.name or gem.nameSpec or "?",
				level = gem.level or 0, quality = gem.quality or 0,
				max_level = data and data.naturalMaxLevel or 20,
				support = data and data.grantedEffect.support and true or false,
				enabled = gem.enabled and true or false, attr = ec_gem_attr(data),
				id = gem.gemId or (data and data.id) or "",
			}
		end
		groups[#groups + 1] = entry
	end
	return json.encode({ ok = true, groups = groups })
end

-- ---------------------------------------------------------------------------
-- Fase 4b: guía, árbol y loadout mejorado. Todo cuelga de una sola tabla local (Lua admite 200
-- locales por bloque y headless.lua ya usa muchas).
-- ---------------------------------------------------------------------------
local EC = { }

-- Item → texto completo que PoB2 vuelve a leer igual.
function EC.itemText(item)
	return item and item:BuildRaw() or nil
end

-- Nodos asignados de un árbol: lista de { id, mode } y la opción elegida de los nodos de atributo.
function EC.specNodes(spec)
	local nodes, overrides = { }, { }
	for id, node in pairs(spec.allocNodes or { }) do
		nodes[#nodes + 1] = { id = id, mode = node.allocMode or 0 }
	end
	table.sort(nodes, function(a, b) return a.id < b.id end)
	for id, o in pairs(spec.hashOverrides or { }) do
		if o and o.dn then overrides[tostring(id)] = o.dn end
	end
	local ascend = spec.curAscendClassName
	if ascend == "None" then ascend = nil end
	return { class = spec.curClassName or "", ascendancy = ascend, version = spec.treeVersion, nodes = nodes, overrides = overrides }
end

function EC.groups(list)
	local out = { }
	for index, group in ipairs(list or { }) do
		local entry = { index = index, enabled = group.enabled and true or false, from_item = group.source ~= nil, gems = { } }
		for _, gem in ipairs(group.gemList or { }) do
			local d = gem.gemData
			entry.gems[#entry.gems + 1] = {
				name = d and d.name or gem.nameSpec or "?", id = gem.gemId or (d and d.id) or "",
				support = d and d.grantedEffect.support and true or false, level = gem.level or 0,
				enabled = gem.enabled and true or false, attr = ec_gem_attr(d),
			}
		end
		out[#out + 1] = entry
	end
	return out
end

-- Etapas de la guía cargada: items de cada conjunto de equipo, cada árbol y cada conjunto de habilidades.
function ec_guide_dump()
	local build = currentBuild()
	if not build or not build.itemsTab then
		return json.encode({ ok = false, error = "No hay guía cargada." })
	end
	local itemsTab = build.itemsTab
	local items = { }
	for _, id in ipairs(itemsTab.itemSetOrderList or { }) do
		local set = itemsTab.itemSets[id]
		local slots = { }
		for slotName, slot in pairs(itemsTab.slots) do
			if not slot.nodeId then
				-- El conjunto activo vive en los slots; los demás, en su tabla.
				local sel = (id == itemsTab.activeItemSetId) and slot.selItemId or (set and set[slotName] and set[slotName].selItemId)
				local item = sel and sel ~= 0 and itemsTab.items[sel]
				if item then slots[slotName] = EC.itemText(item) end
			end
		end
		items[#items + 1] = { id = id, title = set and set.title or "", slots = slots }
	end
	local trees = { }
	for i, spec in ipairs(build.treeTab and build.treeTab.specList or { }) do
		local t = EC.specNodes(spec)
		t.id, t.title = i, spec.title or ""
		trees[#trees + 1] = t
	end
	local skills = { }
	for _, id in ipairs(build.skillsTab.skillSetOrderList or { }) do
		local set = build.skillsTab.skillSets[id]
		skills[#skills + 1] = { id = id, title = set and set.title or "", groups = EC.groups(set and set.socketGroupList) }
	end
	-- Skill principal de la guía (la del conjunto de habilidades activo).
	local main
	local g = build.skillsTab.socketGroupList and build.skillsTab.socketGroupList[build.mainSocketGroup or 0]
	for _, gem in ipairs(g and g.gemList or { }) do
		local d = gem.gemData
		if d and not d.grantedEffect.support then main = d.name break end
	end
	return json.encode({ ok = true, item_sets = items, trees = trees, skill_sets = skills, main_skill = main })
end

-- Árbol activo de la build cargada.
function ec_tree_nodes()
	local build = currentBuild()
	if not build or not build.spec then
		return json.encode({ ok = false, error = "No hay build cargada." })
	end
	local t = EC.specNodes(build.spec)
	t.ok = true
	t.groups = EC.groups(build.skillsTab and build.skillsTab.socketGroupList)
	return json.encode(t)
end

-- Puntos de pasiva a un nivel, con la tabla de actos de PoB2 (como buildMode:EstimatePlayerProgress).
function ec_points(argText)
	local build = currentBuild()
	if not build or not build.spec then
		return json.encode({ ok = false, error = "No hay build cargada." })
	end
	local level = tonumber((json.decode(argText) or { }).level) or build.characterLevel or 1
	local quest = 0
	for _, act in ipairs(build.acts or { }) do
		if act.level <= level then quest = act.questPoints or quest end
	end
	local extra = build.calcsTab.mainOutput and build.calcsTab.mainOutput.ExtraPoints or 0
	local used = build.spec:CountAllocNodes()
	return json.encode({ ok = true, available = math.max(level - 1, 0) + quest + extra, used = used })
end

-- La build con otro item en un slot, sin cambiarla.
function ec_try_item(argText)
	local args = json.decode(argText) or { }
	local build = currentBuild()
	if not build or not build.itemsTab then
		return json.encode({ ok = false, error = "No hay build cargada." })
	end
	local slot = build.itemsTab.slots[args.slot or ""]
	if not slot or slot.nodeId then
		return json.encode({ ok = false, error = "Slot desconocido." })
	end
	local item = new("Item"):Item(((args.item or ""):gsub("\r\n", "\n")))
	if not item.base then
		return json.encode({ ok = false, error = "PoB2 no puede leer este item." })
	end
	local calcFunc, calcBase = build.calcsTab:GetMiscCalculator()
	local useFullDPS = (calcBase and (calcBase.FullDPS or 0) > 0) or false
	local ok, output = pcall(calcFunc, { repSlotName = args.slot, repItem = item }, useFullDPS)
	if not ok or type(output) ~= "table" then
		return json.encode({ ok = false, error = "PoB2 no pudo calcular la build con este item." })
	end
	local stats = pickStats(output)
	stats.IgnoredResists = output.IgnoredResists
	return json.encode({ ok = true, stats = stats })
end

function EC.supportInstance(id)
	local d = data.gems[id]
	if not d or not d.grantedEffect.support then return nil end
	return {
		level = d.naturalMaxLevel or 1, quality = 0, count = 1, enabled = true, enableGlobal1 = true, enableGlobal2 = true,
		gemId = id, gemData = d, nameSpec = d.name, skillId = d.grantedEffectId, statSet = { }, skillMinionSkillStatSetIndexLookup = { },
	}
end

-- Todos los cambios a la vez sobre la build (items, árbol y supports), calcula y la deja como estaba.
-- argText: { items = { slot = texto }, tree = { nodes = { {id, mode} }, overrides = { id = dn } }, supports = { [grupo] = { gemId } } }
function ec_loadout_stats(argText)
	local args = json.decode(argText) or { }
	local build = currentBuild()
	if not build or not build.itemsTab then
		return json.encode({ ok = false, error = "No hay build cargada." })
	end
	local saved = build:SaveDB("exileCompanion")
	local ok, result = pcall(function()
		local itemsTab = build.itemsTab
		for slotName, text in pairs(args.items or { }) do
			local slot = itemsTab.slots[slotName]
			local item = new("Item"):Item((tostring(text):gsub("\r\n", "\n")))
			if slot and not slot.nodeId and item.base then
				itemsTab:AddItem(item, true)
				slot:SetSelItemId(item.id)
			end
		end
		itemsTab:PopulateSlots()
		if args.tree and args.tree.nodes then
			local spec = build.spec
			local hashList, weaponSets, overrides = { }, { }, { }
			for _, n in ipairs(args.tree.nodes) do
				hashList[#hashList + 1] = n.id
				if (n.mode or 0) > 0 then weaponSets[n.id] = n.mode end
			end
			for id, dn in pairs(args.tree.overrides or { }) do
				local node = spec.tree.nodes[tonumber(id)]
				for _, option in ipairs(node and node.options or { }) do
					if option.dn == dn then overrides[tonumber(id)] = option end
				end
			end
			spec:ImportFromNodeList(nil, spec.curClassId, spec.curAscendClassId, spec.curSecondaryAscendClassId or 0, hashList, weaponSets, overrides, { }, nil)
		end
		for index, ids in pairs(args.supports or { }) do
			local group = build.skillsTab.socketGroupList[tonumber(index)]
			if group then
				local list = { }
				for _, gem in ipairs(group.gemList) do
					if not (gem.gemData and gem.gemData.grantedEffect.support) then list[#list + 1] = gem end
				end
				for _, id in ipairs(ids) do
					local g = EC.supportInstance(id)
					if g then list[#list + 1] = g end
				end
				group.gemList = list
			end
		end
		build.modFlag, build.buildFlag = true, true
		runCallback("OnFrame")
		if not build.calcsTab or not build.calcsTab.mainOutput then error("PoB2 no pudo calcular el loadout") end
		local stats = buildStats(build)
		stats.IgnoredResists = build.calcsTab.mainOutput.IgnoredResists
		return stats
	end)
	local back = json.decode(poa_load_build(saved))
	if not ok then
		return json.encode({ ok = false, dirty = not (back and back.ok), error = tostring(result):sub(1, 300) })
	end
	return json.encode({ ok = true, stats = result, dirty = not (back and back.ok) })
end

-- Tamaño del montón de Lua en KB (para medir la memoria del motor).
function ec_heap()
	return json.encode({ ok = true, kb = collectgarbage("count") })
end

-- Guías .build del planificador del juego como etapas (árbol y gemas), con la importación del propio PoB2
-- (BuildExportPoE2.ImportTree / ImportSkills). Cambia la build cargada: el cliente la vuelve a cargar.
-- argText: { files = { { title, text } } } (el texto JSON del .build; así no hay rutas no ASCII en Lua).
function ec_planner_dump(argText)
	local args = json.decode(argText) or { }
	local build = currentBuild()
	if not build or not build.spec or not build.skillsTab then
		return json.encode({ ok = false, error = "No hay build cargada." })
	end
	local BE = require("Modules.BuildExportPoE2")
	local trees, skills, problems = { }, { }, { }
	for i, f in ipairs(args.files or { }) do
		local bt = json.decode(f.text or "")
		if type(bt) ~= "table" then
			problems[#problems + 1] = tostring(f.title) .. ": no es un .build válido"
		else
			local ok, err = pcall(function()
				local spec = new("PassiveSpec"):PassiveSpec(build, latestTreeVersion)
				spec:SelectClass(build.spec.curClassId)
				BE.ImportTree(spec, bt)
				local t = EC.specNodes(spec)
				t.id, t.title = i, f.title
				trees[#trees + 1] = t
				local set = build.skillsTab:NewSkillSet(nil, f.title)
				BE.ImportSkills(build.skillsTab, set, bt)
				skills[#skills + 1] = { id = set.id, title = f.title, groups = EC.groups(set.socketGroupList) }
			end)
			if not ok then problems[#problems + 1] = tostring(f.title) .. ": " .. tostring(err):sub(1, 120) end
		end
	end
	return json.encode({ ok = true, item_sets = { }, trees = trees, skill_sets = skills, problems = problems })
end

-- ---------------------------------------------------------------------------
-- Fase 4d (spec 009): tooltips como los dibuja PoB2 (al estilo del juego). Se recogen las líneas que
-- PoB2 añadiría a su tooltip ({size, text con códigos de color ^x…, font} o {sep = n}) sin dibujar nada.
-- ---------------------------------------------------------------------------
function EC.tooltipRecorder(keepAll)
	local t = { lines = { }, childTooltips = { } }
	function t:AddLine(size, text, font)
		if self.stop then return end
		text = text or ""
		-- Fin del objeto: lo que sigue son diferencias de stats o consejos de PoB2.
		if text:find("Tip: Press Ctrl", 1, true) then
			if not keepAll then self.stop = true end
			return
		end
		self.lines[#self.lines + 1] = { size = size or 16, text = text, font = font or "" }
	end
	function t:AddSeparator(n)
		if self.stop then return end
		local last = self.lines[#self.lines]
		if last and not last.sep then self.lines[#self.lines + 1] = { sep = n or 10 } end
	end
	function t:Clear() self.lines = { } end
	return t
end

function EC.itemTooltip(build, item, slotName)
	local tab = build.itemsTab
	local t = EC.tooltipRecorder()
	local was = tab.showStatDifferences
	tab.showStatDifferences = false
	local ok, err = pcall(tab.AddItemTooltip, tab, t, item, slotName and tab.slots[slotName] or nil)
	tab.showStatDifferences = was
	if not ok then return { error = tostring(err) } end
	return { header = t.tooltipHeader, lines = t.lines }
end

-- argText: { items = { [clave] = texto } } (objetos de la guía). Sin argumentos: lo equipado, por slot.
function ec_item_tooltips(argText)
	local args = json.decode(argText or "{}") or { }
	local build = currentBuild()
	if not build or not build.itemsTab then
		return json.encode({ ok = false, error = "No hay build cargada." })
	end
	local out = { }
	if args.items then
		for key, text in pairs(args.items) do
			local item = new("Item"):Item((text:gsub("\r\n", "\n")))
			if item.base then
				item:BuildModList()
				out[key] = EC.itemTooltip(build, item, nil)
			end
		end
	else
		for name, slot in pairs(build.itemsTab.slots) do
			local item = slot.selItemId and build.itemsTab.items[slot.selItemId]
			if item and not slot.nodeId then
				out[name] = EC.itemTooltip(build, item, name)
			end
		end
	end
	return json.encode({ ok = true, items = out })
end

-- argText: { gems = { { id, level, quality } } } → tooltip de cada gema e icono (ruta de PoB2).
function ec_gem_tooltips(argText)
	local args = json.decode(argText or "{}") or { }
	local build = currentBuild()
	if not build then return json.encode({ ok = false, error = "No hay build cargada." }) end
	local GemTooltip = LoadModule("Classes/GemTooltip")
	local out = { }
	for _, g in ipairs(args.gems or { }) do
		local d = data.gems[g.id or ""]
		if d then
			local inst = { gemId = g.id, gemData = d, level = g.level or d.naturalMaxLevel or 1, quality = g.quality or 0,
				enabled = true, count = 1, nameSpec = d.name, skillId = d.grantedEffectId, statSet = { } }
			local t = EC.tooltipRecorder()
			local ok, err = pcall(GemTooltip.AddGemTooltip, t, build, inst, { })
			out[g.id .. "@" .. tostring(inst.level)] = ok and { lines = t.lines, icon = d.grantedEffect and d.grantedEffect.icon }
				or { error = tostring(err), icon = d.grantedEffect and d.grantedEffect.icon }
		end
	end
	return json.encode({ ok = true, gems = out })
end

-- Si la habilidad principal de la build no hace daño (p. ej. una aura o una habilidad del árbol), se usa
-- como principal el grupo activado que más DPS da, para que las mejoras tengan algo que medir.
-- Situaciones de combate que la app deja marcar: opciones de la configuración de PoB2 que cambian el
-- daño y que las builds suelen dejar sin marcar («while moving», Rage, «Killed Recently»…).
EC.combatVars = {
	{ var = "conditionMoving", label = "Siempre en movimiento" },
	{ var = "multiplierRage", label = "Rage", max = "MaximumRage" },
	{ var = "conditionKilledRecently", label = "Has matado recientemente" },
	{ var = "multiplierKilledRecently", label = "Enemigos matados recientemente" },
	{ var = "conditionLeeching", label = "Haciendo leech" },
	{ var = "buffOnslaught", label = "Con Onslaught" },
	{ var = "conditionHitRecently", label = "Has golpeado recientemente" },
	{ var = "conditionCritRecently", label = "Crítico reciente" },
	{ var = "multiplierCombo", label = "Combo" },
	{ var = "conditionUsingFlask", label = "Con un frasco activo" },
	{ var = "conditionFullLife", label = "Siempre con la vida llena" },
	{ var = "conditionEnemyLowLife", label = "Enemigo con poca vida" },
	{ var = "usePowerCharges", label = "Usas Power Charges" },
	{ var = "useFrenzyCharges", label = "Usas Frenzy Charges" },
}

function EC.configVars()
	local ok, list = pcall(require, "Modules.ConfigOptions")
	local byVar = { }
	for _, v in ipairs(ok and list or { }) do
		if v.var then byVar[v.var] = v end
	end
	return byVar
end

-- set: { var = número } (0 = sin marcar; en las casillas, distinto de 0 = marcada). Recalcula.
function EC.applyConfig(build, set)
	local ct = build.configTab
	if not ct or not ct.configSets or type(set) ~= "table" then return end
	local input = ct.configSets[ct.activeConfigSetId].input
	local vars = EC.configVars()
	for var, val in pairs(set) do
		local v = vars[var]
		if v then
			val = tonumber(val) or 0
			if v.type == "check" then
				input[var] = val ~= 0 or nil
			else
				input[var] = val ~= 0 and val or nil
			end
		end
	end
	ct:BuildModList()
	build.modFlag, build.buildFlag = true, true
	runCallback("OnFrame")
end

function ec_set_config(argText)
	local build = currentBuild()
	if not build then return json.encode({ ok = false, error = "No hay build cargada." }) end
	EC.applyConfig(build, (json.decode(argText or "") or { }).set)
	return json.encode({ ok = true })
end

-- Las situaciones de EC.combatVars que importan a esta build (las que la pestaña Config de PoB2
-- enseñaría), con su valor actual.
function ec_combat_options()
	local build = currentBuild()
	if not build or not build.configTab then return json.encode({ ok = false, error = "No hay build cargada." }) end
	local ct = build.configTab
	local input = ct.configSets[ct.activeConfigSetId].input
	local vars = EC.configVars()
	local out = { }
	local o = build.calcsTab and build.calcsTab.mainOutput or { }
	for _, c in ipairs(EC.combatVars) do
		local v = vars[c.var]
		local control = ct.varControls and ct.varControls[c.var]
		local shown = false
		if control and type(control.shown) == "function" then
			local ok, r = pcall(control.shown)
			shown = ok and r and true or false
		end
		if v and shown then
			local val = input[c.var]
			out[#out + 1] = {
				var = c.var, label = c.label, check = v.type == "check",
				value = (val == true and 1) or tonumber(val) or 0,
				max = c.max and o[c.max] or nil,
			}
		end
	end
	return json.encode({ ok = true, options = out })
end

function ec_fix_main_skill(argText)
	local build = currentBuild()
	if not build or not build.calcsTab or not build.skillsTab then
		return json.encode({ ok = false, error = "No hay build cargada." })
	end
	local function dps()
		local o = build.calcsTab.mainOutput or { }
		return math.max(o.FullDPS or 0, o.CombinedDPS or 0, o.TotalDPS or 0)
	end
	local function recalc()
		build.modFlag, build.buildFlag = true, true
		runCallback("OnFrame")
	end
	-- Skill elegida (por el jugador o la de la guía): su grupo pasa a ser el principal.
	local want = ((argText and argText ~= "" and json.decode(argText)) or { }).name
	if want and want ~= "" then
		want = want:lower()
		for i, g in ipairs(build.skillsTab.socketGroupList) do
			for _, gem in ipairs(g.enabled and g.gemList or { }) do
				local d = gem.gemData
				local name = d and d.name or gem.nameSpec or ""
				if d and not d.grantedEffect.support and name:lower() == want then
					if i ~= build.mainSocketGroup then
						build.mainSocketGroup = i
						recalc()
					end
					return json.encode({ ok = true, changed = true, group = i })
				end
			end
		end
	end
	if dps() > 0 then return json.encode({ ok = true, changed = false }) end
	local orig, best, bestDps = build.mainSocketGroup, nil, 0
	for i, g in ipairs(build.skillsTab.socketGroupList) do
		if g.enabled and i ~= orig then
			build.mainSocketGroup = i
			local ok = pcall(recalc)
			if ok and dps() > bestDps then best, bestDps = i, dps() end
		end
	end
	build.mainSocketGroup = best or orig
	recalc()
	return json.encode({ ok = true, changed = best ~= nil, group = best })
end

-- argText: texto de un objeto → lo que PoB2 dice que cambia al equiparlo («Equipping this item in X will
-- give you:», ganancias en verde y pérdidas en rojo), como en su tooltip con las diferencias activadas.
function ec_compare_tooltip(argText)
	local build = currentBuild()
	if not build or not build.itemsTab then
		return json.encode({ ok = false, error = "No hay build cargada." })
	end
	local item = new("Item"):Item(((argText or ""):gsub("\r\n", "\n")))
	if not item.base then return json.encode({ ok = false, error = "PoB2 no puede leer este objeto." }) end
	item:BuildModList()
	local tab = build.itemsTab
	local t = EC.tooltipRecorder(true)
	local was = tab.showStatDifferences
	tab.showStatDifferences = true
	local ok, err = pcall(tab.AddItemTooltip, tab, t, item, nil)
	tab.showStatDifferences = was
	if not ok then return json.encode({ ok = false, error = tostring(err) }) end
	local out, on = { }, false
	for _, l in ipairs(t.lines) do
		if l.text and (l.text:find("will give you", 1, true) or l.text:find("Equipping this item", 1, true)) then on = true end
		if on then out[#out + 1] = l end
	end
	return json.encode({ ok = true, lines = out })
end
