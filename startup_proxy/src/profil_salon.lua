-- Diagnostic du salon (`profil_zones=on`, builds locaux seulement) : chaque fonction globale du salon,
-- ses gestionnaires d'événements et les méthodes de SetupParameters sont chronométrés.
--   - chaque appel devient une zone « lua:<nom> » du fichier des zones de l'exe (zones.rs), à sa place
--     dans l'arbre des zones natives du thread principal ;
--   - un appel le plus externe de plus de SEUIL est résumé dans RolloverProxy.log : temps propre
--     (sans les fonctions chronométrées qu'il appelle) et total de chaque fonction, et nombre d'appels.
-- Natives (zones.rs) :
--   Civ6Proxy_ProfilDebut()     -> note l'instant de début (pile native)
--   Civ6Proxy_ProfilFin(nom)    -> ferme la zone, rend sa durée en microsecondes
--   Civ6Proxy_ProfilMarque([nom]) -> zone depuis la marque précédente (étapes de SetupParameters)
--   Civ6Proxy_Journal(texte)    -> écrit dans RolloverProxy.log
-- Le code généré par zones.rs (`bloc_profil`) suit ce bloc, dans la même fonction : il appelle
-- Envelopper, Evenement et Gestionnaire pour chaque nom relevé dans le source du salon.
local debut, fin, journal = Civ6Proxy_ProfilDebut, Civ6Proxy_ProfilFin, Civ6Proxy_Journal;
local SEUIL = 20000; -- µs
local profondeur = 0;
local enfants = {};   -- [profondeur] = µs passées dans les appels chronométrés enfants
local cumul = {};     -- nom -> { total, propre, appels } pendant l'appel le plus externe
local etapes = {};    -- étape signalée par SetupParameters (ProfileStep) -> µs, même appel
local ecrits = {};    -- « partie|j<n>:<paramètre> <config avant> -> <valeur> » -> nombre, même appel
local originaux = {}; -- enveloppe -> fonction d'origine
local enveloppes = {}; -- fonction d'origine -> enveloppe

local function Resumer(nom, us)
	local t = {};
	for n, c in pairs(cumul) do
		t[#t + 1] = { n, c };
	end
	table.sort(t, function(a, b) return a[2][2] > b[2][2]; end);
	local morceaux = {};
	for i = 1, math.min(12, #t) do
		local c = t[i][2];
		morceaux[#morceaux + 1] = string.format("%s %.1f/%.1f ms x%d", t[i][1], c[2] / 1000, c[1] / 1000, c[3]);
	end
	local e = {};
	for n, v in pairs(etapes) do
		e[#e + 1] = { n, v };
	end
	table.sort(e, function(a, b) return a[2] > b[2]; end);
	local textes = {};
	for i = 1, math.min(8, #e) do
		textes[#textes + 1] = string.format("%s %.1f ms", e[i][1], e[i][2] / 1000);
	end
	local w = {};
	for n, c in pairs(ecrits) do
		w[#w + 1] = c > 1 and (n .. " x" .. c) or n;
	end
	table.sort(w);
	while #w > 16 do table.remove(w); end
	journal(string.format("profil salon : %s %.1f ms ; propre/total : %s%s%s", nom, us / 1000, table.concat(morceaux, ", "),
		#textes > 0 and (" ; étapes : " .. table.concat(textes, ", ")) or "",
		#w > 0 and (" ; écrits : " .. table.concat(w, ", ")) or ""));
end

local function Terminer(nom, ok, ...)
	local us = fin(nom);
	local propre = us - (enfants[profondeur] or 0);
	profondeur = profondeur - 1;
	if profondeur > 0 then
		enfants[profondeur] = (enfants[profondeur] or 0) + us;
	end
	local c = cumul[nom];
	if c == nil then
		c = { 0, 0, 0 };
		cumul[nom] = c;
	end
	c[1] = c[1] + us;
	c[2] = c[2] + propre;
	c[3] = c[3] + 1;
	if profondeur == 0 then
		if us >= SEUIL then
			pcall(Resumer, nom, us);
		end
		cumul = {};
		etapes = {};
		ecrits = {};
	end
	if not ok then
		error((...), 0);
	end
	return ...;
end

local function Envelopper(nom, f)
	if type(f) ~= "function" or originaux[f] then return f; end
	if enveloppes[f] then return enveloppes[f]; end
	local e = function(...)
		profondeur = profondeur + 1;
		enfants[profondeur] = 0;
		debut();
		return Terminer(nom, pcall(f, ...));
	end
	originaux[e] = f;
	enveloppes[f] = e;
	return e;
end

-- Le salon s'est déjà inscrit aux événements (Initialize, avant ce bloc) avec ses fonctions d'origine :
-- les remplacer par leurs enveloppes.
local function Evenement(evenement, e)
	local f = originaux[e];
	if f == nil then return; end
	local ok, ev = pcall(evenement);
	if not ok or ev == nil then return; end
	pcall(ev.Remove, f);
	pcall(ev.Add, e);
end

local function Gestionnaire(poser, e)
	if originaux[e] ~= nil then pcall(poser, e); end
end

-- Écritures dans la configuration pendant un appel chronométré : une écriture pendant un rafraîchissement
-- en relance un autre (g_NeedsAdditionalRefresh), d'où la valeur lue avant, pour voir ce qui diffère.
local function Texte(v)
	if type(v) ~= "table" then return tostring(v); end
	if v.Value ~= nil then return tostring(v.Value); end
	local t = {};
	for i, x in ipairs(v) do
		if i > 4 then t[#t + 1] = "…"; break; end
		t[#t + 1] = Texte(x);
	end
	return "{" .. table.concat(t, ",") .. "}";
end

if type(SetupParameters) == "table" and type(SetupParameters.Config_WriteParameterValues) == "function" then
	local ecrire = SetupParameters.Config_WriteParameterValues;
	SetupParameters.Config_WriteParameterValues = function(self, p, ...)
		if profondeur > 0 and type(p) == "table" then
			pcall(function()
				local avant = self:Config_ReadParameterValues(p);
				local cle = string.format("%s:%s %s -> %s", self.PlayerId and ("j" .. tostring(self.PlayerId)) or "partie",
					tostring(p.ParameterId), Texte(avant), Texte(p.Value));
				ecrits[cle] = (ecrits[cle] or 0) + 1;
			end);
		end
		return ecrire(self, p, ...);
	end;
end

-- Toutes les écritures de clés (Config_Write, valeurs annexes comprises, que l'écriture du dirigeant
-- fait sans passer par Config_WriteParameterValues) : clé, nombre d'écritures qui changent la valeur
-- ou non, et un exemple de changement (valeurs longues : leur longueur).
local function Court(v)
	local t = Texte(v);
	if string.len(t) > 24 then return "#" .. string.len(t); end
	return t;
end
if type(SetupParameters) == "table" and type(SetupParameters.Config_Write) == "function"
	and type(SetupParameters.Config_Read) == "function" then
	local cfgEcrire, cfgLire = SetupParameters.Config_Write, SetupParameters.Config_Read;
	local exemples = {};
	SetupParameters.Config_Write = function(self, groupe, id, valeur, ...)
		if profondeur > 0 then
			pcall(function()
				local avant = cfgLire(self, groupe, id);
				local change = Texte(avant) ~= Texte(valeur);
				local cle = "clé " .. tostring(id) .. (change and " changée" or " identique");
				ecrits[cle] = (ecrits[cle] or 0) + 1;
				if change and ecrits[cle] == 1 then
					ecrits[cle .. " (" .. (self.PlayerId and ("j" .. tostring(self.PlayerId)) or "partie") .. " "
						.. Court(avant) .. " -> " .. Court(valeur) .. ")"] = 0;
				end
			end);
		end
		return cfgEcrire(self, groupe, id, valeur, ...);
	end;
end

if type(SetupParameters) == "table" then
	local noms = {};
	for k, v in pairs(SetupParameters) do
		-- Utility_ToBool et Utility_SortFunction : des centaines de milliers d'appels minuscules par clic,
		-- qui satureraient le tampon des zones.
		if type(v) == "function" and k ~= "Utility_ToBool" and k ~= "Utility_SortFunction" then noms[#noms + 1] = k; end
	end
	for _, k in ipairs(noms) do
		SetupParameters[k] = Envelopper("SP:" .. k, SetupParameters[k]);
	end
end

-- Étapes signalées par SetupParameters.lua (Data_DiscoverParameters, UpdateVisualization) : sans profil,
-- BeginProfiling et ProfileStep n'y font rien. Chaque étape devient une zone « lua:étape:<nom> ».
local marque = Civ6Proxy_ProfilMarque;
if marque ~= nil then
	BeginProfiling = function() marque(); end;
	ProfileStep = function(etape)
		local us = marque("étape:" .. tostring(etape));
		if us ~= nil and profondeur > 0 then
			local nom = tostring(etape);
			etapes[nom] = (etapes[nom] or 0) + us;
		end
	end;
end
