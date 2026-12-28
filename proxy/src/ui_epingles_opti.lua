-- ===========================================================================
-- Civ6RolloverProxy (src/ui_epingles_opti.lua) : moins de travail à chaque PlayerInfoChanged (voir
-- map_pins/README.md). Avec `ui_epingles=on`, le proxy l'ajoute à la fin de MapPinManager.lua (et de
-- ses versions DMT ou CQUI) et de MapPinListPanel.lua, précédé de `local EpinglesOpti_Ctx = "<fichier>"`.
-- Chaque PlayerInfoChanged reconstruisait tout, pour n'importe quel joueur et n'importe quelle valeur
-- changée (votes et pause de MPH, renvois identiques) :
-- - les drapeaux et la liste ne sont reconstruits que si une épingle visible du joueur local a
--   changé (position, nom, icône), si une épingle devient visible ou invisible pour lui, ou si
--   l'ensemble des joueurs change. Une épingle qu'il ne voit pas (privée, ou partagée avec une autre
--   équipe) ne reconstruit rien chez lui : son drapeau et sa ligne seraient cachés ;
-- - pendant une reconstruction des drapeaux, MapPinFlag.GetMapPin lit une seule fois la table
--   GetMapPins() de chaque joueur, au lieu d'environ 7 fois par drapeau ;
-- - une suppression retire seulement les drapeaux et les lignes concernés ; pour les autres
--   changements, la liste fermée n'est reconstruite qu'à son ouverture.
-- Le bloc peut s'exécuter plusieurs fois dans un même contexte (fichier de base inclus par un mod,
-- puis le mod) : une fonction déjà enveloppée ne l'est pas deux fois. Tout s'exécute sous pcall ; un
-- échec écrit `EpinglesOpti <fichier> echec <erreur>` et laisse le script hôte intact.
-- ===========================================================================
do
local EpinglesOpti_Ok, EpinglesOpti_Err = pcall(function()
	local CTX = EpinglesOpti_Ctx;
	local S = EpinglesOpti_Etat;
	if S == nil then
		S = { wrapped = {} };
		EpinglesOpti_Etat = S;
	end
	local unpack = unpack or table.unpack;

	local function Pack(...)
		return select("#", ...), { ... };
	end

	-- Keep values, never pin objects: receiving a configuration replaces its pins.
	local function Snapshot(ids, cache)
		local view = { viewer = Game.GetLocalPlayer(), roster = table.concat(ids, ",") };
		for _, id in ipairs(ids) do
			local cfg = PlayerConfigurations[id];
			if cfg then
				local pins = {};
				view[id] = pins;
				local live = cfg:GetMapPins();
				if cache then cache[id] = live; end
				for key, pin in pairs(live) do
					if pin:IsVisible(view.viewer) then
						pins[key] = { x = pin:GetHexX(), y = pin:GetHexY(), name = pin:GetName(), icon = pin:GetIconName() };
					end
				end
			end
		end
		return view;
	end

	-- Only the sender's configuration changed. Leave additions, edits and visibility changes to the game.
	local function ApplyRemovals(ids, player, remove)
		local view = S.drawn;
		if not view or view.viewer ~= Game.GetLocalPlayer() or view.roster ~= table.concat(ids, ",") then return false; end
		local old = view[player];
		if not old then
			for _, id in ipairs(ids) do
				if id == player and PlayerConfigurations[id] then return false; end
			end
			return player ~= nil and player >= 0;
		end
		if not PlayerConfigurations[player] then return false; end
		local pins = PlayerConfigurations[player]:GetMapPins();
		for id, pin in pairs(pins) do
			local prev = old[id];
			if pin:IsVisible(view.viewer) then
				if not prev or prev.x ~= pin:GetHexX() or prev.y ~= pin:GetHexY()
					or prev.name ~= pin:GetName() or prev.icon ~= pin:GetIconName() then return false; end
			elseif prev then
				return false;
			end
		end
		local gone;
		for id in pairs(old) do
			if not pins[id] then
				gone = gone or {};
				gone[#gone + 1] = id;
			end
		end
		if not gone then return true; end
		local ok, removed = pcall(remove, player, gone, old);
		S.cache = nil;
		if not ok or not removed then return false; end
		for _, id in ipairs(gone) do old[id] = nil; end
		return true;
	end

	-- Joueurs dont MapPinManager dessine les épingles (Refresh), et ceux de la liste (BuildMapPinList).
	local function HumanIDs()
		local ids = {};
		for _, p in ipairs(Game.GetPlayers{ Alive = true, Human = true }) do
			ids[#ids + 1] = p:GetID();
		end
		return ids;
	end
	local function MajorIDs()
		local ids = {};
		for id = 0, GameDefines.MAX_MAJOR_CIVS - 1 do
			ids[#ids + 1] = id;
		end
		return ids;
	end

	-- Appelle f(...) entre before() et after(), même si f lève une erreur (qui est relancée).
	local function Around(f, before, after)
		local w = function(...)
			before();
			local n, r = Pack(pcall(f, ...));
			after();
			if not r[1] then
				error(r[2], 0);
			end
			return unpack(r, 2, n);
		end
		S.wrapped[w] = true;
		return w;
	end

	-- Remplace le gestionnaire inscrit à Events.PlayerInfoChanged par w(base).
	local function Rewire(f, make)
		if type(f) ~= "function" or S.wrapped[f] then
			return f;
		end
		local w = make(f);
		S.wrapped[w] = true;
		Events.PlayerInfoChanged.Remove(f);
		Events.PlayerInfoChanged.Add(w);
		return w;
	end

	if CTX == "mappinmanager.lua" or CTX == "mappinmanager_dmt.lua" or CTX == "mappinmanager_cqui.lua" then
		if MapPinFlag ~= nil and type(MapPinFlag.GetMapPin) == "function" and not S.wrapped[MapPinFlag.GetMapPin] then
			local base = MapPinFlag.GetMapPin;
			local w = function(self, ...)
				local cache = S.cache;
				if cache == nil or self.m_Player == nil or self.m_pinID == nil then
					return base(self, ...);
				end
				local id = self.m_Player:GetID();
				local pins = cache[id];
				if pins == nil then
					pins = PlayerConfigurations[id]:GetMapPins();
					cache[id] = pins;
				end
				return pins[self.m_pinID];
			end
			S.wrapped[w] = true;
			MapPinFlag.GetMapPin = w;
		end
		-- Remember the order while all pins are valid. Never ask a deleted stack member for its ID.
		if type(SortPinStack) == "function" and not S.wrapped[SortPinStack] then
			local sort = SortPinStack;
			SortPinStack = function(stack)
				sort(stack);
				if #stack > 1 then
					local order = {};
					for i, pin in ipairs(stack) do
						order[i] = { player = pin:GetPlayerID(), id = pin:GetID() };
					end
					S.order[stack] = order;
				end
			end;
			S.wrapped[SortPinStack] = true;
		end
		local function RemoveFlags(player, gone, old)
			if not m_MapPinStacks or not GetMapPinFlag then return false; end
			local w, h = Map.GetGridSize();
			for _, id in ipairs(gone) do
				local pin = old[id];
				local stack = m_MapPinStacks[pin.y % h][pin.x % w];
				local flag = GetMapPinFlag(player, id);
				if not flag or not stack then return false; end
				local order = S.order[stack];
				if not order then
					if #stack ~= 1 then return false; end
					table.remove(stack);
				else
					local at = 1;
					while order[at] and (order[at].player ~= player or order[at].id ~= id) do at = at + 1; end
					if not order[at] then return false; end
					table.remove(order, at);
					table.remove(stack, at);
					for i = at, #order do
						local other = order[i];
						local live = PlayerConfigurations[other.player]:GetMapPinID(other.id);
						if live and live:IsVisible(S.drawn.viewer) then
							stack[i] = live;
							S.cache = { [other.player] = { [other.id] = live } };
							GetMapPinFlag(other.player, other.id):UpdatePosition();
							S.cache = nil;
						end
					end
				end
				flag:destroy();
			end
			return true;
		end
		if type(Refresh) == "function" and not S.wrapped[Refresh] then
			Refresh = Around(Refresh, function()
				S.cache, S.order = {}, {};
				S.drawn = Snapshot(HumanIDs(), S.cache);
			end, function()
				S.cache = nil;
			end);
		end
		OnPlayerInfoChanged = Rewire(OnPlayerInfoChanged, function(base)
			return function(playerID, ...)
				if ApplyRemovals(HumanIDs(), playerID, RemoveFlags) then return; end
				return base(playerID, ...);
			end
		end);
	elseif CTX == "mappinlistpanel.lua" then
		local panel = ContextPtr:LookUpControl("/InGame/MinimapPanel/MapPinListPanel");
		local function RemoveRows(player, gone)
			local rows = m_playerMapPins and m_playerMapPins[player];
			if not rows then return false; end
			local stack = Controls.MapPinEntryStack;
			for _, id in ipairs(gone) do
				if not rows[id] then return false; end
				stack:DestroyChild(rows[id].Root);
				rows[id] = nil;
			end
			-- Same height limit as BuildMapPinList in Base and MPH.
			stack:CalculateSize();
			Controls.MapPinScrollPanel:SetSizeY(math.min(15 * 25 - 1, stack:GetSizeY()));
			Controls.MapPinStack:CalculateSize();
			return true;
		end
		if type(BuildMapPinList) == "function" and not S.wrapped[BuildMapPinList] then
			local function Remember()
				S.drawn = Snapshot(MajorIDs());
				S.dirty = false;
			end
			Remember(); -- Initialize already built the list.
			BuildMapPinList = Around(BuildMapPinList, Remember, function() end);
			if panel and panel.RegisterWhenShown then
				panel:RegisterWhenShown(function()
					if S.dirty then BuildMapPinList(); end
				end);
			end
		end
		OnPlayerInfoChanged = Rewire(OnPlayerInfoChanged, function(base)
			return function(playerID, ...)
				if not S.dirty and ApplyRemovals(MajorIDs(), playerID, RemoveRows) then return; end
				if panel and panel.RegisterWhenShown and panel:IsHidden() then
					S.dirty = true;
					return;
				end
				return base(playerID, ...);
			end
		end);
	end
	print("EpinglesOpti\t" .. CTX .. "\tactif");
end);
if not EpinglesOpti_Ok then
	print("EpinglesOpti\t" .. tostring(EpinglesOpti_Ctx) .. "\techec\t" .. tostring(EpinglesOpti_Err));
end
end
