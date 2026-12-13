package com.lagradost.cloudstream3;

import kotlin.jvm.internal.DefaultConstructorMarker;

public class ActorData {
    private Actor actor;
    private ActorRole role;
    private String voiceActor;
    private Actor imageActor;

    public ActorData(Actor actor) {
        this(actor, ActorRole.Other, null, null);
    }

    public ActorData(Actor actor, ActorRole role, String voiceActor, Actor imageActor) {
        this.actor = actor;
        this.role = role;
        this.voiceActor = voiceActor;
        this.imageActor = imageActor;
    }

    public ActorData(Actor actor, ActorRole role, String voiceActor, Actor imageActor,
                     int mask, DefaultConstructorMarker marker) {
        this.actor = actor;
        this.role = (mask & 2) != 0 ? ActorRole.Other : role;
        this.voiceActor = (mask & 4) != 0 ? null : voiceActor;
        this.imageActor = (mask & 8) != 0 ? null : imageActor;
    }

    public Actor getActor() { return actor; }
    public void setActor(Actor actor) { this.actor = actor; }
    public ActorRole getRole() { return role; }
    public void setRole(ActorRole role) { this.role = role; }
    public String getVoiceActor() { return voiceActor; }
    public void setVoiceActor(String voiceActor) { this.voiceActor = voiceActor; }
    public Actor getImageActor() { return imageActor; }
    public void setImageActor(Actor imageActor) { this.imageActor = imageActor; }
}
