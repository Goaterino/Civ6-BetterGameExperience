-- Civ6RolloverProxy (src/ui_epingles_plans.lua): remove obsolete plans after placement.
do
local ok, err = pcall(function()
	if EpinglesPlans_Pose or Modding.IsModActive("4ecfcc62-5471-4435-b295-590df213e8d8") then
		return; -- Detailed Map Tacks has its own prompt and setting.
	end
	EpinglesPlans_Pose = true;

	local function Obsolete(icon, placed)
		if placed ~= true then
			return icon and (icon == placed.Icon or icon == "ICON_" .. placed.ImprovementType);
		end
		if icon == "ICON_MAP_PIN_DISTRICT" then return true; end
		local key = icon and icon:match("^ICON_(.+)$");
		if not key then return false; end
		if key:match("^DISTRICT_") then return GameInfo.Districts[key] ~= nil; end
		if key:match("^IMPROVEMENT_") then return GameInfo.Improvements[key] ~= nil; end
		local building = key:match("^BUILDING_") and GameInfo.Buildings[key];
		return building and building.IsWonder;
	end

	local pending, transferred;
	local function Place(player, x, y, placed)
		if not placed or not PlayersVisibility[player] or not PlayersVisibility[player]:IsVisible(x, y) then return; end
		if not pending then pending = { player = player }; end
		local row = pending[y] or {};
		pending[y] = row;
		if row[x] ~= true then row[x] = placed; end
	end

	local function Flush()
		local batch, transfers = pending, transferred;
		pending, transferred = nil, nil;
		if not batch or batch.player ~= Game.GetLocalPlayer() then return; end
		local player = batch.player;
		local cfg = PlayerConfigurations[player];
		if not cfg then return; end

		-- Read live pins once: another handler may already have removed one.
		local ids = {};
		for _, pin in pairs(cfg:GetMapPins()) do
			local row = batch[pin:GetHexY()];
			local placed = row and row[pin:GetHexX()];
			if placed and pin:GetPlayerID() == player and Obsolete(pin:GetIconName(), placed) then
				local x, y = pin:GetHexX(), pin:GetHexY();
				local plot = PlayersVisibility[player]:IsVisible(x, y) and Map.GetPlot(x, y);
				if plot and plot:GetOwner() == player then
					local city = transfers and Cities.GetPlotPurchaseCity(plot);
					if not city or not transfers[city:GetID()] then
						ids[#ids + 1] = pin:GetID();
					end
				end
			end
		end
		local changed = false;
		for _, id in ipairs(ids) do
			cfg:DeleteMapPin(id);
			if not cfg:GetMapPinID(id) then changed = true; end
		end
		if changed then Network.BroadcastPlayerInfo(); end
	end

	local function Local(player)
		return player ~= nil and player >= 0 and player == Game.GetLocalPlayer();
	end

	-- The game also announces the contents of a save while loading the view.
	local ready = false;
	Events.LoadGameViewStateDone.Add(function()
		if ready then return; end
		ready = true;
		Events.CityAddedToMap.Add(function(player, cityID, x, y)
			if Local(player) then Place(player, x, y, true); end
		end);
		Events.DistrictAddedToMap.Add(function(player, districtID, cityID, x, y, district)
			if Local(player) and GameInfo.Districts[district] then Place(player, x, y, true); end
		end);
		Events.BuildingAddedToMap.Add(function(x, y, building, player)
			if not Local(player) then return; end
			local row = GameInfo.Buildings[building];
			if row and row.IsWonder then Place(player, x, y, true); end
		end);
		Events.ImprovementAddedToMap.Add(function(x, y, improvement, player)
			if Local(player) then Place(player, x, y, GameInfo.Improvements[improvement]); end
		end);
		Events.CityTransfered.Add(function(player, cityID)
			if not Local(player) then return; end
			transferred = transferred or {};
			transferred[cityID] = true;
		end);
		Events.LocalPlayerChanged.Add(function() pending, transferred = nil, nil; end);
		Events.GameCoreEventPublishComplete.Add(Flush);
	end);
end);
if not ok then print("EpinglesPlans\techec\t" .. tostring(err)); end
end
