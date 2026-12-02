import ActivityKit
import SwiftUI
import WidgetKit

@main
struct TurnWidget: Widget {
  var body: some WidgetConfiguration {
    ActivityConfiguration(for: TurnAttributes.self) { context in
      HStack(spacing: 12) {
        Image(systemName: icon(context)).font(.title2).accessibilityHidden(true)
        VStack(alignment: .leading, spacing: 4) {
          if !context.state.terminal {
            HStack {
              Text(context.isStale ? "In attesa di aggiornamenti" : context.state.label)
              if !context.isStale && context.state.phase == "running" {
                Text(context.attributes.started, style: .timer).monospacedDigit()
              }
            }.font(.caption).foregroundStyle(.secondary)
          }
          Text(context.attributes.title).font(.headline).lineLimit(1).privacySensitive()
          if context.state.terminal {
            Text(context.state.label).font(.subheadline).foregroundStyle(.secondary)
          } else if !context.isStale && !context.state.preview.isEmpty {
            Text(context.state.preview).font(.subheadline).lineLimit(2).privacySensitive()
          }
        }
        Spacer(minLength: 0)
      }.padding().activityBackgroundTint(.black.opacity(0.82))
        .foregroundStyle(.white).activitySystemActionForegroundColor(.white)
        .widgetURL(context.attributes.chatURL)
    } dynamicIsland: { context in
      DynamicIsland {
        DynamicIslandExpandedRegion(.leading) { Image(systemName: icon(context)).accessibilityHidden(true) }
        DynamicIslandExpandedRegion(.trailing) {
          if !context.state.terminal && !context.isStale && context.state.phase == "running" {
            Text(context.attributes.started, style: .timer).monospacedDigit()
          }
        }
        DynamicIslandExpandedRegion(.bottom) {
          VStack(alignment: .leading, spacing: 4) {
            Text(context.attributes.title).font(.headline).lineLimit(1)
            Text(context.state.terminal ? context.state.label : context.isStale || context.state.phase == "stale" ? "In attesa di aggiornamenti" : context.state.preview)
              .font(.caption).lineLimit(2)
          }.frame(maxWidth: .infinity, alignment: .leading).privacySensitive()
        }
      } compactLeading: { Image(systemName: "bubble.left.fill").accessibilityLabel("AuraChat") }
      compactTrailing: {
        if context.state.terminal { Image(systemName: context.state.icon).accessibilityLabel(context.state.label) }
        else if context.isStale || context.state.phase == "stale" { Image(systemName: "clock").accessibilityLabel("In attesa di aggiornamenti") }
        else { Text(context.attributes.started, style: .timer).monospacedDigit().frame(maxWidth: 48) }
      } minimal: { Image(systemName: icon(context)).accessibilityLabel(context.isStale && !context.state.terminal ? "In attesa di aggiornamenti" : context.state.label) }
      .widgetURL(context.attributes.chatURL)
    }
  }
  private func icon(_ context: ActivityViewContext<TurnAttributes>) -> String {
    context.isStale && !context.state.terminal ? "clock" : context.state.icon
  }
}
