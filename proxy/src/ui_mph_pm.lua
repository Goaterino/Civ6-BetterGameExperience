-- ===========================================================================
-- Civ6RolloverProxy (src/ui_mph_pm.lua), ajouté par le proxy à la fin de data/MP_helper.lua de
-- Multiplayer Helper (script de gameplay). Au départ d'un joueur, MPH (OnDrop) note les points de
-- mouvement de ses unités et les met à 0, pour que l'IA qui reprend le joueur ne les joue pas. À son
-- retour (OnConnect, RestoreUnits), il les AJOUTE à ceux qu'elles ont. Si un début de tour les a
-- remis à neuf entre les deux, les unités ont leur maximum plus la valeur notée : 4 PM pour un colon
-- au T1 (BGE-804165, BGE-407E6F). Chaque machine le fait de son côté, hors du flux des commandes.
--
-- Quand le proxy garde humain le slot d'un joueur parti (Civ6RolloverProxy_SlotGarde() == 1 :
-- détours de src/drop_slot.rs posés et protection des départs active, donc chez tout le monde),
-- aucune IA ne joue pour lui : OnDrop ne fait plus rien, et les mouvements restent ceux du jeu.
-- OnConnect ne rend que ce qu'OnDrop a retenu sur cette machine : rien quand le slot reste humain,
-- et plus d'erreur Lua pour un joueur dont le départ n'a pas été vu (machine qui a rechargé
-- entre-temps). Sans cette protection, tout est comme avant : l'IA reprend le joueur, MPH
-- immobilise et rend comme il l'a toujours fait.
-- Une fonction appelée puis effacée : ses locales ne comptent pas dans le bloc principal du fichier.
-- ===========================================================================
BGD_MphPm = function()
	if type(OnDrop) ~= "function" or type(OnConnect) ~= "function" then
		print("BGE - MPH : OnDrop ou OnConnect introuvable, départs laissés à MPH");
		return;
	end
	local BGD_OnDrop = OnDrop;
	local BGD_OnConnect = OnConnect;
	-- Joueurs dont MPH a retenu les mouvements sur cette machine, pas encore revenus.
	local m_Retenus = {};

	local function SlotGarde()
		return Civ6RolloverProxy_SlotGarde ~= nil and Civ6RolloverProxy_SlotGarde() == 1;
	end

	local function Drop(playerID)
		if SlotGarde() then
			print("BGE - MPH : départ du joueur", playerID, ": slot gardé humain, mouvements laissés au jeu");
			return;
		end
		m_Retenus[playerID] = true;
		return BGD_OnDrop(playerID);
	end

	local function Connect(playerID)
		if not m_Retenus[playerID] then
			print("BGE - MPH : retour du joueur", playerID, ": aucun mouvement retenu, rien à rendre");
			return;
		end
		m_Retenus[playerID] = nil;
		return BGD_OnConnect(playerID);
	end

	-- Chaque paire retire puis remet : si Remove manquait, les fonctions de MPH resteraient seules.
	if not pcall(function() LuaEvents.UICPLPlayerDrop.Remove(BGD_OnDrop); end) then
		print("BGE - MPH : LuaEvents.UICPLPlayerDrop.Remove indisponible, départs laissés à MPH");
		return;
	end
	LuaEvents.UICPLPlayerDrop.Add(Drop);
	if not pcall(function() LuaEvents.UICPLPlayerConnect.Remove(BGD_OnConnect); end) then
		-- Départ filtré, retour d'origine : sous POL, RestoreUnits lèverait sur Drop_Data vide.
		LuaEvents.UICPLPlayerDrop.Remove(Drop);
		LuaEvents.UICPLPlayerDrop.Add(BGD_OnDrop);
		print("BGE - MPH : LuaEvents.UICPLPlayerConnect.Remove indisponible, départs laissés à MPH");
		return;
	end
	LuaEvents.UICPLPlayerConnect.Add(Connect);
	OnDrop = Drop;
	OnConnect = Connect;
end
BGD_MphPm();
BGD_MphPm = nil;
