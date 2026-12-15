-- ===========================================================================
-- BetterGameDLLs (src/mods/ressources_equipe.lua), ajouté par le proxy à la fin de
-- WorldViewIconsManager.lua (celui du jeu, ou celui de Better Spectator Mod), après son Initialize().
-- D'après Team Resource Visibility Sharing (号码菌) : une ressource que le joueur ne voit pas encore,
-- mais qu'un coéquipier voit, est montrée sur la carte en icône pâle (celle du brouillard).
-- Réécrit :
-- - GetNonEmptyAt du fichier est enveloppée, pas recopiée : la version de BSM reste intacte ;
-- - Initialize n'est pas rappelé (le mod le rappelait : tous les écouteurs du fichier doublés) ;
-- - les ressources des coéquipiers sont lues dès le chargement de la partie (le mod attendait la
--   fin du premier tour), au début et à la fin de chaque tour, et à chaque technologie ou dogme
--   d'un coéquipier, toutes les ressources qu'il révèle (le mod s'arrêtait à la première) ;
-- - rien sans joueur local, la table repart de zéro quand il change (hotseat).
-- Rien n'est écrit dans la partie : ajout local, sans effet sur la synchro.
-- ===========================================================================
(function()
	local BGD_vues = {};	-- index de ressource -> vrai : vue par un coéquipier
	local BGD_nb = 0;

	local function BGD_Equipiers()
		local ids = {};
		local loc = Game.GetLocalPlayer();
		if loc == nil or loc < 0 then return ids, nil; end
		local pLoc = Players[loc];
		if pLoc == nil then return ids, nil; end
		local team = pLoc:GetTeam();
		for _, id in ipairs(PlayerManager.GetAliveMajorIDs()) do
			local p = Players[id];
			if id ~= loc and p ~= nil and p:GetTeam() == team then
				table.insert(ids, id);
			end
		end
		return ids, pLoc;
	end

	-- Marque une ressource ; vrai si le joueur local ne la voyait pas (il faut redessiner).
	local function BGD_Marquer(row, pLocRes)
		if BGD_vues[row.Index] then return false; end
		BGD_vues[row.Index] = true;
		BGD_nb = BGD_nb + 1;
		return pLocRes == nil or not pLocRes:IsResourceVisible(row.Hash);
	end

	-- Ressources qu'un coéquipier voit ; redessine si l'une est nouvelle pour le joueur local.
	local function BGD_Relire()
		local ids, pLoc = BGD_Equipiers();
		if pLoc == nil or #ids == 0 then return; end
		local pLocRes = pLoc:GetResources();
		local redessiner = false;
		for row in GameInfo.Resources() do
			if not BGD_vues[row.Index] and (row.PrereqTech ~= nil or row.PrereqCivic ~= nil)
				and not pLocRes:IsResourceVisible(row.Hash) then
				for _, id in ipairs(ids) do
					local pRes = Players[id]:GetResources();
					if pRes ~= nil and pRes:IsResourceVisible(row.Hash) then
						redessiner = BGD_Marquer(row, pLocRes) or redessiner;
						break;
					end
				end
			end
		end
		if redessiner then Rebuild(); end
	end

	local function BGD_EstEquipier(player)
		local loc = Game.GetLocalPlayer();
		if loc == nil or loc < 0 or player == nil or player == loc then return false; end
		local pLoc, p = Players[loc], Players[player];
		return pLoc ~= nil and p ~= nil and pLoc:GetTeam() == p:GetTeam();
	end

	-- Technologie ou dogme d'un coéquipier : les ressources qu'il révèle, toutes, sans attendre que
	-- le cache de l'interface ait suivi ; puis la relecture, pour les autres sources.
	local function BGD_Debloque(player, colonne, typeDebloque)
		if not BGD_EstEquipier(player) or typeDebloque == nil then return; end
		local pLoc = Players[Game.GetLocalPlayer()];
		local pLocRes = pLoc ~= nil and pLoc:GetResources() or nil;
		local redessiner = false;
		for row in GameInfo.Resources() do
			if row[colonne] == typeDebloque then
				redessiner = BGD_Marquer(row, pLocRes) or redessiner;
			end
		end
		if redessiner then Rebuild(); end
		BGD_Relire();
	end

	local BGD_GetNonEmptyAt_jeu = GetNonEmptyAt;
	function GetNonEmptyAt(plotIndex, state)
		local pInstance = BGD_GetNonEmptyAt_jeu(plotIndex, state);
		if BGD_nb == 0 then return pInstance; end
		local pVis = PlayerVisibilityManager.GetPlayerVisibility(Game.GetLocalObserver());
		local pPlot = Map.GetPlotByIndex(plotIndex);
		if pVis == nil or pPlot == nil then return pInstance; end
		local eVue = pVis:GetLayerValue(VisibilityLayerTypes.RESOURCES, plotIndex);
		if eVue ~= nil and eVue ~= -1 then return pInstance; end	-- le jeu l'a montrée
		local eType = pPlot:GetResourceType();
		if eType == nil or eType == -1 or not BGD_vues[eType] then return pInstance; end
		if pPlot:GetDistrictType() > 0 or pPlot:IsCity() then return pInstance; end
		if not GameCapabilities.HasCapability("CAPABILITY_DISPLAY_MINIMAP_RESOURCES") then return pInstance; end
		pInstance = GetInstanceAt(plotIndex);
		SetResourceIcon(pInstance, pPlot, eType, RevealedState.REVEALED);
		return pInstance;
	end

	-- Un quartier posé sur une ressource que seul un coéquipier voit : le jeu ne redessine pas la case.
	local function BGD_QuartierPose(playerID, districtID, cityID, iX, iY)
		if BGD_nb == 0 or not UI.IsInGame() then return; end
		local pVis = PlayerVisibilityManager.GetPlayerVisibility(Game.GetLocalObserver());
		if pVis == nil then return; end
		local plotIndex = GetPlotIndex(iX, iY);
		if plotIndex == nil or plotIndex == -1 then return; end
		local etat = pVis:GetState(iX, iY);
		if etat == RevealedState.HIDDEN then
			UnloadResourceIconAt(plotIndex);
		elseif etat == RevealedState.REVEALED then
			ChangeToMidFog(plotIndex);
		elseif etat == RevealedState.VISIBLE then
			ChangeToVisible(plotIndex);
		end
	end

	local function BGD_JoueurChange()
		BGD_vues = {};
		BGD_nb = 0;
		BGD_Relire();
	end

	Events.LoadGameViewStateDone.Add(BGD_Relire);
	Events.LocalPlayerTurnBegin.Add(BGD_Relire);
	Events.LocalPlayerTurnEnd.Add(BGD_Relire);
	Events.LocalPlayerChanged.Add(BGD_JoueurChange);
	Events.DistrictAddedToMap.Add(BGD_QuartierPose);
	Events.ResearchCompleted.Add(function(player, tech)
		local t = GameInfo.Technologies[tech];
		BGD_Debloque(player, "PrereqTech", t ~= nil and t.TechnologyType or nil);
	end);
	Events.CivicCompleted.Add(function(player, civic)
		local c = GameInfo.Civics[civic];
		BGD_Debloque(player, "PrereqCivic", c ~= nil and c.CivicType or nil);
	end);
	-- Contexte rechargé en cours de partie (LoadGameViewStateDone déjà passé).
	if UI.IsInGame() then pcall(BGD_Relire); end
end)();
