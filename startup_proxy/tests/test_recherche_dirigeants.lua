-- Test hors jeu de src/recherche_dirigeants.lua : filtre, dimensions du cadre, et pas de recalcul
-- quand le salon repasse sur une liste dont les valeurs n'ont pas changé.
--   lua startup_proxy/tests/test_recherche_dirigeants.lua
local function ReadFile(path)
	local f = assert(io.open(path, "rb"));
	local s = f:read("a");
	f:close();
	return s;
end

local dir = (arg and arg[0] or ""):match("^(.*)[/\\]") or ".";
local SOURCE = ReadFile(dir .. "/../src/recherche_dirigeants.lua");

local failures = 0;
local function Expect(name, ok)
	print((ok and "ok      " or "FAIL    ") .. name);
	if not ok then failures = failures + 1; end
end

-- Un contrôle : taille, décalage, ancre.
local function Control(x, y, anchor)
	local c = { x = x or 0, y = y or 0, ox = 0, oy = 0, anchor = anchor or "L,T", hidden = false, text = "" };
	function c:GetSizeX() return self.x; end
	function c:GetSizeY() return self.y; end
	function c:SetSizeX(v) self.x = v; end
	function c:SetSizeY(v) self.y = v; end
	function c:GetOffsetX() return self.ox; end
	function c:GetOffsetY() return self.oy; end
	function c:SetOffsetX(v) self.ox = v; end
	function c:SetOffsetY(v) self.oy = v; end
	function c:GetAnchor() return self.anchor; end
	function c:ReprocessAnchoring() end
	function c:SetHide(v) self.hidden = v; end
	function c:SetText(v) self.text = v; end
	function c:GetText() return self.text; end
	return c;
end

local LIGNE, LARGEUR_LIGNE, BARRE = 20, 300, 12;

-- sansCache : le pilote de MPH (stagingroom.lua), qui reconstruit toutes les lignes à chaque appel.
local function NewLobby(sansCache)
	local stats = { calculs = 0, reconstructions = 0 };
	local stack = Control(0, 0);
	local grid = Control(0, 0);
	local panel = Control(0, 0, "L,T");
	local bar = Control(BARRE, 0);
	function panel:GetScrollBar() return bar; end
	function panel:SetScrollValue() end
	local list = { open = false, rows = 0 };
	function list:GetGrid() return grid; end
	function list:GetScrollPanel() return panel; end
	function list:GetStack() return stack; end
	function list:IsOpen() return self.open; end
	function list:IsOffBottom() return false; end
	function list:RegisterOpenToggleCallback(f) self.toggle = f; end
	-- Le jeu donne au cadre la taille des lignes et de la barre, sans marge ni entête.
	function list:CalculateInternals()
		stats.calculs = stats.calculs + 1;
		stack.x = self.rows > 0 and LARGEUR_LIGNE or 0;
		grid.x = stack.x + BARRE;
		grid.y = self.rows * LIGNE;
	end

	-- Le pilote du jeu (PlayerSetupLogic.lua) : rien quand les valeurs sont celles de la dernière fois.
	local cache;
	local pilote = {
		UpdateValues = function(values)
			local refresh = sansCache or not cache or #cache ~= #values;
			if not refresh then
				for i, v in ipairs(values) do
					if cache[i].Value ~= v.Value then refresh = true; break; end
				end
			end
			if refresh then
				stats.reconstructions = stats.reconstructions + 1;
				list.rows = #values;
				list:CalculateInternals();
				cache = values;
			end
		end,
	};
	local instance = { PlayerPullDown = list };
	local parametres = { Controls = { PlayerLeader = { pilote } } };

	local env = {
		ipairs = ipairs, pairs = pairs, pcall = pcall, print = print, tostring = tostring, type = type,
		math = math, string = string, table = table,
		Locale = { ToLower = string.lower, Lookup = function(s) return s; end },
		CachedQuery = function() return {}; end,
		BGD_Txt = function(s) return s; end,
		ContextPtr = {
			BuildInstanceForControl = function(_, _, t)
				t.Conteneur = Control(0, 30);
				t.Fond = Control(0, 0);
				t.Indication = Control(0, 0);
				t.Champ = Control(0, 0);
				function t.Champ:RegisterStringChangedCallback(f) t.saisie = f; end
				function t.Champ:TakeFocus() end
			end,
		},
		GetPlayerParameters = function() return parametres; end,
		SetupLeaderPulldown = function() end,
		SetupSplitLeaderPulldown = function() end,
	};
	env.SetupSplitLeaderPulldown = function() end;
	assert(load(SOURCE, "@recherche_dirigeants.lua", "t", env))();
	env.SetupSplitLeaderPulldown(0, instance, "PlayerPullDown");
	return { stats = stats, grid = grid, list = list, pilote = pilote, entete = list.BGD_RechercheDirigeants };
end

local function Valeurs(n)
	local t = {};
	for i = 1, n do t[i] = { Value = "LEADER_" .. i, Name = "Dirigeant " .. i }; end
	return t;
end

for _, sansCache in ipairs({ false, true }) do
	print(sansCache and "-- pilote de MPH, sans cache" or "-- pilote du jeu, avec cache");
	local valeurs = Valeurs(93);
	local s = NewLobby(sansCache);
	Expect("l'entête est posé", s.entete ~= nil);
	s.pilote.UpdateValues(valeurs);
	local largeur, hauteur = s.grid.x, s.grid.y;
	Expect("première liste : marges et entête ajoutés", largeur == LARGEUR_LIGNE + BARRE + 12 and hauteur == 93 * LIGNE + 30);

	local avant = s.stats.calculs;
	for _ = 1, 12 do s.pilote.UpdateValues(valeurs); end
	Expect("mêmes valeurs : aucun recalcul ni reconstruction", s.stats.calculs == avant and s.stats.reconstructions == 1);
	Expect("mêmes valeurs : cadre inchangé", s.grid.x == largeur and s.grid.y == hauteur);

	-- Une copie des mêmes valeurs (nouvelle table, comme après une actualisation du jeu).
	local copie = Valeurs(93);
	s.pilote.UpdateValues(copie);
	Expect("copie identique : aucun recalcul", s.stats.calculs == avant);

	local moins = Valeurs(92);
	s.pilote.UpdateValues(moins);
	Expect("valeurs changées : liste reconstruite et cadre réajusté",
		s.stats.reconstructions >= 2 and s.grid.x == largeur and s.grid.y == 92 * LIGNE + 30);

	-- Recherche : la liste est filtrée, le cadre garde la hauteur de la liste complète.
	s.entete.Champ:SetText("dirigeant 9");
	s.entete.saisie();
	Expect("recherche : liste filtrée", s.list.rows == 4);  -- 9, 90, 91, 92
	Expect("recherche : hauteur gardée", s.grid.y == 92 * LIGNE + 30);
	local pendant = s.stats.calculs;
	s.pilote.UpdateValues(moins);
	Expect("recherche en cours : le salon réapplique le filtre", s.list.rows == 4 and s.stats.calculs > pendant);

	-- Réouverture : saisie effacée, liste complète.
	s.list.open = true;
	s.list.toggle(true);
	Expect("réouverture : liste complète", s.list.rows == 92 and s.entete.Champ:GetText() == "");
	local apres = s.stats.calculs;
	s.pilote.UpdateValues(moins);
	Expect("après réouverture : aucun recalcul", s.stats.calculs == apres);
end

print(failures == 0 and "all passed" or (failures .. " failure(s)"));
os.exit(failures == 0 and 0 or 1);
