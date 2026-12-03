import 'package:flutter/material.dart';
import 'package:flutter_svg/flutter_svg.dart';

import 'aura_icons.dart';
import 'history_v3.dart';
import 'ui.dart';

class LibraryDrawer extends StatelessWidget {
  const LibraryDrawer({
    super.key,
    required this.index,
    required this.folds,
    required this.email,
    required this.libraryVisible,
    required this.onLibrary,
    required this.onSearch,
    required this.onSkills,
    required this.onSelect,
    required this.onNew,
    required this.onSignOut,
    this.selectedId,
    this.working = const {},
  });

  final ChatIndex index;
  final LibraryFolds folds;
  final String email;
  final bool libraryVisible;
  final String? selectedId;
  final Set<String> working;
  final VoidCallback onLibrary, onSearch, onSkills, onSignOut;
  final ValueChanged<Map<String, dynamic>> onSelect;
  final ValueChanged<String?>? onNew;

  @override
  Widget build(BuildContext context) {
    void choose(VoidCallback action) {
      Scaffold.of(context).closeDrawer();
      action();
    }

    return Drawer(
      width: (MediaQuery.sizeOf(context).width * .82).clamp(0, 390),
      backgroundColor: sidebar,
      surfaceTintColor: Colors.transparent,
      shape: const RoundedRectangleBorder(
        borderRadius: BorderRadius.horizontal(right: Radius.circular(28)),
      ),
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
                    ListTile(
                      leading: const Icon(Icons.folder_open_outlined),
                      title: const Text('Chat e progetti'),
                      selected: libraryVisible,
                      selectedColor: textColor,
                      selectedTileColor: panel,
                      shape: RoundedRectangleBorder(
                        borderRadius: BorderRadius.circular(14),
                      ),
                      onTap: () => choose(onLibrary),
                    ),
                    ListTile(
                      leading: const Icon(Icons.description_outlined),
                      title: const Text('Skill'),
                      onTap: () => choose(onSkills),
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
                            child: TextButton.icon(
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
