function score(value, query, isName) {
  const base = isName ? 0 : 30;
  if (value === query) return base;
  const lengthPenalty = Math.min(64, value.length - query.length);
  const start = value.indexOf(query);
  if (start === 0) return base + 2 + lengthPenalty;
  if (start > 0) {
    const markers = isName ? "-_/" : " -_/";
    for (let at = start; at !== -1; at = value.indexOf(query, at + 1)) {
      if (markers.includes(value[at - 1])) return base + 4 + at * 2 + lengthPenalty;
    }
    return base + 6 + start * 2 + lengthPenalty;
  }
  if (!isName) return Infinity;

  const first = value.indexOf(query[0]);
  if (first < 0) return Infinity;
  let last = first;
  for (let i = 1; i < query.length; i++) {
    last = value.indexOf(query[i], last + 1);
    if (last < 0) return Infinity;
  }
  const skippedCharacterPenalty = (last - first + 1 - query.length) * 4;
  return 100 + first * 2 + skippedCharacterPenalty + lengthPenalty;
}

export function rankSkills(skills, query) {
  if (!query) return skills.map((skill) => ({ skill, score: 0 }));
  const rows = [];
  for (const skill of skills) {
    const name = score(skill.name.toLowerCase(), query, true);
    const description = score(skill.description.toLowerCase().normalize("NFC"), query, false);
    const best = Math.min(name, description);
    if (best !== Infinity) rows.push({ skill, score: best });
  }
  return rows.sort((a, b) => a.score - b.score || a.skill.name.localeCompare(b.skill.name));
}
