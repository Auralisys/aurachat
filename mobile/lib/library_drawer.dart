import 'package:flutter/material.dart';
import 'package:flutter_svg/flutter_svg.dart';

import 'aura_icons.dart';
import 'history_v3.dart';
import 'ui.dart';

/// Sidebar entries that replace the main content, as on the desktop.
enum HomeSection { dashboard, library, skills }

class LibraryDrawer extends StatelessWidget {
  const LibraryDrawer({
    super.key,
    required this.index,
    required this.folds,
    required this.email,
    required this.section,
    required this.onLibrary,
    required this.onSearch,
    required this.onSkills,
    required this.onDashboard,
    required this.onSelect,
    required this.onNew,
    required this.onSignOut,
    required this.onClose,
    this.selectedId,
    this.working = const {},
  });

  final ChatIndex index;
  final LibraryFolds folds;
  final String email;

  /// Section shown in the main content; null while a chat is open.
  final HomeSection? section;
  final String? selectedId;
  final Set<String> working;
  final VoidCallback onLibrary,
      onSearch,
      onSkills,
      onDashboard,
      onSignOut,
      onClose;
  final ValueChanged<Map<String, dynamic>> onSelect;
  final ValueChanged<String?>? onNew;

  @override
  Widget build(BuildContext context) {
    void choose(VoidCallback action) {
      onClose();
      action();
    }

    Widget entry(
      HomeSection value,
      IconData icon,
      String label,
      VoidCallback action,
    ) => RDTile(
      leading: Icon(icon),
      title: Text(label),
      selected: section == value,
      selectedColor: textColor,
      selectedTileColor: panel,
      shape: RoundedRectangleBorder(borderRadius: BorderRadius.circular(14)),
      onTap: () => choose(action),
    );

    return Material(
      color: sidebar,
      child: SafeArea(
        child: Column(
          crossAxisAlignment: CrossAxisAlignment.stretch,
          children: [
            Padding(
              padding: const EdgeInsets.fromLTRB(24, 20, 16, 12),
              child: Row(
                children: [
                  SvgPicture.asset('assets/logo.svg', width: 26, height: 26),
                  const SizedBox(width: 10),
                  const Expanded(
                    child: Text(
                      'AuraChat',
                      style: TextStyle(
                        fontSize: 22,
                        fontWeight: FontWeight.w600,
                      ),
                    ),
                  ),
                  RoundButton(
                    icon: Icons.search_rounded,
                    label: 'Cerca chat',
                    onPressed: () => choose(onSearch),
                  ),
                ],
              ),
            ),
            Expanded(
              child: ChatLibrary(
                key: const PageStorageKey('library-drawer'),
                projects: index.projects,
                chats: index.chats,
                agents: index.agents,
                selectedId: selectedId,
                working: working,
                folds: folds,
                onSelect: (chat) => choose(() => onSelect(chat)),
                onNew: onNew == null
                    ? null
                    : (project) => choose(() => onNew!(project)),
                drawerHeader: Column(
                  children: [
                    entry(
                      HomeSection.dashboard,
                      Icons.home_outlined,
                      'Dashboard',
                      onDashboard,
                    ),
                    entry(
                      HomeSection.library,
                      Icons.folder_open_outlined,
                      'Chat e progetti',
                      onLibrary,
                    ),
                    entry(
                      HomeSection.skills,
                      Icons.description_outlined,
                      'Skill',
                      onSkills,
                    ),
                    const Divider(height: 32, indent: 16, endIndent: 16),
                  ],
                ),
              ),
            ),
            Padding(
              padding: const EdgeInsets.fromLTRB(20, 8, 20, 20),
              child: Column(
                crossAxisAlignment: CrossAxisAlignment.start,
                children: [
                  Row(
                    children: [
                      Expanded(
                        child: Align(
                          alignment: Alignment.centerLeft,
                          heightFactor: 1,
                          child: GlassSurface(
                            emphasized: onNew != null,
                            child: RDButton.textIcon(
                              style: glassButtonStyle(),
                              onPressed: onNew == null
                                  ? null
                                  : () => choose(() => onNew!(null)),
                              icon: const AuraGlyph('new_chat', size: 20),
                              label: const Text('Nuova chat'),
                            ),
                          ),
                        ),
                      ),
                      const SizedBox(width: 12),
                      RoundButton(
                        icon: Icons.logout_rounded,
                        label: 'Esci dall’account',
                        onPressed: onSignOut,
                      ),
                    ],
                  ),
                  const SizedBox(height: 16),
                  Text(
                    email,
                    maxLines: 1,
                    overflow: TextOverflow.ellipsis,
                    style: const TextStyle(color: muted, fontSize: 12),
                  ),
                ],
              ),
            ),
          ],
        ),
      ),
    );
  }
}
