const leads = [
  ['Maya Chen', 'Harbor Robotics Lab', 'underwater mapping', 'your team’s low-cost sonar work'],
  ['Jonah Rivera', 'Hudson Urban Systems', 'housing research', 'your parcel-level study of permit delays'],
  ['Priya Shah', 'East River Computing', 'accessible interfaces', 'your study of keyboard-only navigation'],
  ['Eli Morgan', 'Civic Data Lab', 'public data tools', 'your work linking transit data and street accessibility'],
  ['Nora Haddad', 'Queens Mobility Lab', 'transit research', 'your project comparing bus speeds before and after redesigns'],
  ['Sam Okafor', 'Canal Materials Lab', 'materials research', 'your research on reusing construction aggregate'],
  ['Leah Park', 'Borough Energy Group', 'building energy', 'your work measuring heat loss in older apartment buildings'],
  ['Alex Silva', 'Fieldnote', 'Fieldnote’s import flow', 'the way Fieldnote previews messy CSV data before importing it'],
  ['Jamie Torres', 'Blockline', 'Blockline’s permitting tools', 'the timeline view that explains where a permit is waiting'],
  ['Taylor Brooks', 'Switchyard', 'Switchyard’s search', 'the way a search result links directly to its source record']
];

export function makeDrafts() {
  return leads.map(([name, organization, topic, detail], index) => {
    const first = name.split(' ')[0];
    const opener = `I was interested in ${detail}.`;
    const campaign = index < 7 ? 'Professor' : 'Startup';
    return {
      id: index + 1,
      name,
      organization,
      campaign,
      to: `${name.toLowerCase().replace(' ', '.')}@example.org`,
      subject: `Summer 2027 interest in ${topic}`,
      body: `Hi ${first},\n\n${opener} I’m Andrew, a graduating senior interested in contributing to work like this in Summer 2027.\n\n${index < 7 ? 'Would you have time for a brief conversation about the project and whether there might be a way for me to help this summer?' : 'Would you be open to a 15-minute chat about the product and where I might help this summer? I’m also happy to meet for coffee in NYC.'}\n\nThanks,\nAndrew`,
      contact: 'https://example.org/',
      source: 'https://example.org/',
      state: 'Review',
      attempts: 0
    };
  });
}

export const getOpener = (body) => body.trim().split(/\n\s*\n/).find((part) =>
  !/^(hi|hello|dear)\b[^\n]*,$/i.test(part.trim()))?.split('\n')[0] ?? '';

export function canApprove({ to, subject, body, contact, source }) {
  return /^[^\s@,;<>]+@[^\s@,;<>]+\.[^\s@,;<>]+$/.test(to.trim()) &&
    [subject, body, contact, source].every((value) => value.trim()) &&
    !/\{\{[^}]+\}\}|\[(?:name|company|project|insert[^\]]*)\]/i.test(subject + '\n' + body);
}

export function editDraft(draft, field, value) {
  if (draft[field] === value) return;
  draft[field] = value;
  if (draft.state === 'Approved') draft.state = 'Review';
}

export function demoOutcome(scenario, position, attempt) {
  if (scenario !== 'mixed' || attempt > 1) return 'Sent';
  return position === 1 ? 'Failed' : position === 2 ? 'Needs check' : 'Sent';
}
